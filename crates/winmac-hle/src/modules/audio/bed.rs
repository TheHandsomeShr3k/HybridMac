//! macOS port, `WINMAC_AUDIO_BED=stereo|5.1|7.1` (unset: nothing changes):
//! the speakers the title is told of, what a console's sound settings are for.
//!
//! The title asks the endpoint's spatial client for its speakers and mixes
//! every voice into each of them. Our silent endpoint names eight, and Wine's
//! client none at all, so the title falls back to a set of its own. A Mac
//! that plays two channels then has the title mix the others for nothing.
//! With the switch both name the speakers it asks for and no dynamic
//! objects, as a console set to stereo does.
//!
//! The title has the last word: what it asks a stream for is in the log
//! ("the title's sound stream"), and it gets it as before. With
//! `WINMAC_AUDIO_BED=log` that is all: nothing is changed, but the host's
//! answers and the title's wishes are logged for a real endpoint too.
#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Foundation::{E_INVALIDARG, E_POINTER};
use windows::Win32::Media::Audio::{
    AudioObjectType, AudioObjectType_BackLeft, AudioObjectType_BackRight,
    AudioObjectType_FrontCenter, AudioObjectType_FrontLeft, AudioObjectType_FrontRight,
    AudioObjectType_LowFrequency, AudioObjectType_SideLeft, AudioObjectType_SideRight,
    DEVICE_STATE, EDataFlow, ERole, IAudioFormatEnumerator, IMMDevice, IMMDevice_Impl,
    IMMDeviceCollection, IMMDeviceCollection_Impl, IMMDeviceEnumerator, IMMDeviceEnumerator_Impl,
    IMMNotificationClient, ISpatialAudioClient, ISpatialAudioClient_Impl,
    SpatialAudioObjectRenderStreamActivationParams, WAVEFORMATEX, eRender,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX, STGM};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::core::{GUID, Interface, PCWSTR, PWSTR, Ref, Result, implement};

const STEREO: i32 = AudioObjectType_FrontLeft.0 | AudioObjectType_FrontRight.0;
const FIVE: i32 = STEREO
    | AudioObjectType_FrontCenter.0
    | AudioObjectType_LowFrequency.0
    | AudioObjectType_SideLeft.0
    | AudioObjectType_SideRight.0;
/// A 7.1 bed.
pub(super) const SEVEN: i32 = FIVE | AudioObjectType_BackLeft.0 | AudioObjectType_BackRight.0;

const LOG: &str = "log";

/// Whether a real endpoint is watched or told: `WINMAC_AUDIO_BED` is one of its values.
pub(super) fn wanted() -> bool {
    chosen().is_some() || std::env::var("WINMAC_AUDIO_BED").as_deref() == Ok(LOG)
}

/// The speakers `WINMAC_AUDIO_BED` asks for.
pub(super) fn chosen() -> Option<i32> {
    static BED: OnceLock<Option<i32>> = OnceLock::new();
    *BED.get_or_init(|| {
        let v = std::env::var("WINMAC_AUDIO_BED").ok();
        let bed = named(v.as_deref());
        match (bed, v) {
            (Some(mask), Some(v)) => tracing::info!("WINMAC_AUDIO_BED={v}: the title is told of speakers {mask:#x} and no dynamic objects"),
            (None, Some(v)) if v != "0" && v != LOG && !v.is_empty() => tracing::warn!("WINMAC_AUDIO_BED={v}: not stereo, 5.1 or 7.1; nothing changes"),
            _ => {}
        }
        bed
    })
}

fn named(v: Option<&str>) -> Option<i32> {
    match v? {
        "stereo" | "2.0" => Some(STEREO),
        "5.1" => Some(FIVE),
        "7.1" => Some(SEVEN),
        _ => None,
    }
}

/// What the title asks its stream for, in the log.
pub(super) fn asked(params: *const PROPVARIANT, silent: bool) {
    if params.is_null() {
        return;
    }
    // SAFETY: the title passes a VT_BLOB holding the activation parameters.
    let blob = unsafe { (&*params).Anonymous.Anonymous.Anonymous.blob };
    if (blob.cbSize as usize) < size_of::<SpatialAudioObjectRenderStreamActivationParams>()
        || blob.pBlobData.is_null()
    {
        return;
    }
    // SAFETY: the blob is at least as big as the (packed) structure.
    let p = unsafe {
        blob.pBlobData
            .cast::<SpatialAudioObjectRenderStreamActivationParams>()
            .read_unaligned()
    };
    let (mask, dynamic, category) = (p.StaticObjectTypeMask.0, p.MaxDynamicObjectCount, p.Category.0);
    tracing::info!(silent, "the title's sound stream: speakers {mask:#x} ({}), at most {dynamic} dynamic objects, category {category}", mask.count_ones());
}

/// The host's enumerator, whose playback devices name the speakers `mask`
/// (`None`: the host's own answer).
pub(super) fn told(host: IMMDeviceEnumerator, mask: Option<i32>) -> IMMDeviceEnumerator {
    Enumerator { host, mask }.into()
}

#[implement(IMMDeviceEnumerator)]
struct Enumerator {
    host: IMMDeviceEnumerator,
    mask: Option<i32>,
}

impl Enumerator_Impl {
    fn device(&self, host: IMMDevice) -> IMMDevice {
        Device { host, mask: self.mask }.into()
    }
}

impl IMMDeviceEnumerator_Impl for Enumerator_Impl {
    fn EnumAudioEndpoints(&self, flow: EDataFlow, mask: DEVICE_STATE) -> Result<IMMDeviceCollection> {
        // SAFETY: the title's arguments, passed on to the host's enumerator.
        let host = unsafe { self.host.EnumAudioEndpoints(flow, mask)? };
        if flow != eRender {
            return Ok(host);
        }
        Ok(Devices { host, mask: self.mask }.into())
    }
    fn GetDefaultAudioEndpoint(&self, flow: EDataFlow, role: ERole) -> Result<IMMDevice> {
        // SAFETY: as above.
        let host = unsafe { self.host.GetDefaultAudioEndpoint(flow, role)? };
        Ok(if flow == eRender { self.device(host) } else { host })
    }
    fn GetDevice(&self, id: &PCWSTR) -> Result<IMMDevice> {
        // A device by its name may be a microphone; it has no spatial client to ask, so nothing changes for it.
        // SAFETY: as above.
        unsafe { self.host.GetDevice(*id) }.map(|host| self.device(host))
    }
    fn RegisterEndpointNotificationCallback(&self, client: Ref<IMMNotificationClient>) -> Result<()> {
        // SAFETY: the title's callback, registered with the host's enumerator.
        unsafe { self.host.RegisterEndpointNotificationCallback(client.as_ref()) }
    }
    fn UnregisterEndpointNotificationCallback(&self, client: Ref<IMMNotificationClient>) -> Result<()> {
        // SAFETY: as above.
        unsafe { self.host.UnregisterEndpointNotificationCallback(client.as_ref()) }
    }
}

#[implement(IMMDeviceCollection)]
struct Devices {
    host: IMMDeviceCollection,
    mask: Option<i32>,
}

impl IMMDeviceCollection_Impl for Devices_Impl {
    fn GetCount(&self) -> Result<u32> {
        // SAFETY: a plain call on a live collection.
        unsafe { self.host.GetCount() }
    }
    fn Item(&self, index: u32) -> Result<IMMDevice> {
        // SAFETY: as above.
        let host = unsafe { self.host.Item(index)? };
        Ok(Device { host, mask: self.mask }.into())
    }
}

#[implement(IMMDevice)]
struct Device {
    host: IMMDevice,
    mask: Option<i32>,
}

impl IMMDevice_Impl for Device_Impl {
    fn Activate(&self, iid: *const GUID, context: CLSCTX, params: *const PROPVARIANT, out: *mut *mut c_void) -> Result<()> {
        if iid.is_null() || out.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: the title's arguments, passed on to the host's device.
        unsafe { (self.host.vtable().Activate)(self.host.as_raw(), iid, context, params, out).ok()? };
        // SAFETY: non-null, checked above; the host stored an owned interface of the kind asked for.
        unsafe {
            if *iid == ISpatialAudioClient::IID && !(*out).is_null() {
                let host = ISpatialAudioClient::from_raw(*out);
                let client: ISpatialAudioClient = Client { host, mask: self.mask }.into();
                *out = client.into_raw();
            }
        }
        Ok(())
    }
    fn OpenPropertyStore(&self, access: STGM) -> Result<IPropertyStore> {
        // SAFETY: the title's argument, passed on.
        unsafe { self.host.OpenPropertyStore(access) }
    }
    fn GetId(&self) -> Result<PWSTR> {
        // SAFETY: a plain call; the caller frees the host's string.
        unsafe { self.host.GetId() }
    }
    fn GetState(&self) -> Result<DEVICE_STATE> {
        // SAFETY: a plain call on a live device.
        unsafe { self.host.GetState() }
    }
}

#[implement(ISpatialAudioClient)]
struct Client {
    host: ISpatialAudioClient,
    mask: Option<i32>,
}

impl ISpatialAudioClient_Impl for Client_Impl {
    fn GetStaticObjectPosition(&self, kind: AudioObjectType, x: *mut f32, y: *mut f32, z: *mut f32) -> Result<()> {
        // SAFETY: the title's arguments, passed on to the host's client.
        unsafe { self.host.GetStaticObjectPosition(kind, x, y, z) }
    }
    fn GetNativeStaticObjectTypeMask(&self) -> Result<AudioObjectType> {
        if let Some(mask) = self.mask {
            return Ok(AudioObjectType(mask));
        }
        // SAFETY: a plain call on a live client.
        let theirs = unsafe { self.host.GetNativeStaticObjectTypeMask() };
        tracing::info!("the host names the speakers {:x?}", theirs.as_ref().map(|m| m.0));
        theirs
    }
    fn GetMaxDynamicObjectCount(&self) -> Result<u32> {
        if self.mask.is_some() {
            return Ok(0);
        }
        // SAFETY: as above.
        let theirs = unsafe { self.host.GetMaxDynamicObjectCount() };
        tracing::info!("the host takes {theirs:?} dynamic objects");
        theirs
    }
    fn GetSupportedAudioObjectFormatEnumerator(&self) -> Result<IAudioFormatEnumerator> {
        // SAFETY: a plain call on a live client.
        unsafe { self.host.GetSupportedAudioObjectFormatEnumerator() }
    }
    fn GetMaxFrameCount(&self, format: *const WAVEFORMATEX) -> Result<u32> {
        // SAFETY: the title's argument, passed on.
        unsafe { self.host.GetMaxFrameCount(format) }
    }
    fn IsAudioObjectFormatSupported(&self, format: *const WAVEFORMATEX) -> Result<()> {
        // SAFETY: as above.
        unsafe { self.host.IsAudioObjectFormatSupported(format) }
    }
    fn IsSpatialAudioStreamAvailable(&self, stream: *const GUID, info: *const PROPVARIANT) -> Result<()> {
        // SAFETY: as above.
        unsafe { (self.host.vtable().IsSpatialAudioStreamAvailable)(self.host.as_raw(), stream, info).ok() }
    }
    fn ActivateSpatialAudioStream(&self, params: *const PROPVARIANT, iid: *const GUID, stream: *mut *mut c_void) -> Result<()> {
        if iid.is_null() || stream.is_null() {
            return Err(E_INVALIDARG.into());
        }
        asked(params, false);
        // SAFETY: as above.
        unsafe { (self.host.vtable().ActivateSpatialAudioStream)(self.host.as_raw(), params, iid, stream).ok() }
    }
}

#[cfg(test)]
mod tests {
    use super::super::silent::silent_device;
    use super::*;
    use windows::Win32::Foundation::E_NOTIMPL;

    #[test]
    fn the_switch_names_three_beds() {
        assert_eq!(named(None), None);
        assert_eq!(named(Some("0")), None);
        assert_eq!(named(Some("mono")), None);
        assert_eq!(named(Some("stereo")).map(i32::count_ones), Some(2));
        assert_eq!(named(Some("5.1")).map(i32::count_ones), Some(6));
        assert_eq!(named(Some("7.1")).map(i32::count_ones), Some(8));
    }

    /// A host with one playback device, our silent one.
    #[implement(IMMDeviceEnumerator)]
    struct Host;

    impl IMMDeviceEnumerator_Impl for Host_Impl {
        fn EnumAudioEndpoints(&self, _: EDataFlow, _: DEVICE_STATE) -> Result<IMMDeviceCollection> {
            Err(E_NOTIMPL.into())
        }
        fn GetDefaultAudioEndpoint(&self, _: EDataFlow, _: ERole) -> Result<IMMDevice> {
            Ok(silent_device())
        }
        fn GetDevice(&self, _: &PCWSTR) -> Result<IMMDevice> {
            Ok(silent_device())
        }
        fn RegisterEndpointNotificationCallback(&self, _: Ref<IMMNotificationClient>) -> Result<()> {
            Ok(())
        }
        fn UnregisterEndpointNotificationCallback(&self, _: Ref<IMMNotificationClient>) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_told_device_answers_for_its_speakers_and_passes_the_rest_on() {
        let enumerator = told(Host.into(), Some(STEREO));
        // SAFETY: COM calls on our own objects.
        unsafe {
            let device = enumerator.GetDefaultAudioEndpoint(eRender, ERole(0)).unwrap();
            let host: IMMDevice = silent_device();
            assert_eq!(device.GetId().unwrap().to_string().unwrap(), host.GetId().unwrap().to_string().unwrap());
            assert_eq!(device.GetState().unwrap(), host.GetState().unwrap());
            let client: ISpatialAudioClient = device.Activate(CLSCTX(1), None).unwrap();
            assert_eq!(client.GetNativeStaticObjectTypeMask().unwrap().0, STEREO);
            assert_eq!(client.GetMaxDynamicObjectCount().unwrap(), 0);
            assert_eq!(client.GetSupportedAudioObjectFormatEnumerator().unwrap().GetCount().unwrap(), 1);
            let theirs: ISpatialAudioClient = host.Activate(CLSCTX(1), None).unwrap();
            assert_eq!(theirs.GetNativeStaticObjectTypeMask().unwrap().0.count_ones(), 8);
            // Only watched: the host's own answers.
            let watched = told(Host.into(), None).GetDefaultAudioEndpoint(eRender, ERole(0)).unwrap();
            let watched: ISpatialAudioClient = watched.Activate(CLSCTX(1), None).unwrap();
            assert_eq!(watched.GetNativeStaticObjectTypeMask().unwrap(), theirs.GetNativeStaticObjectTypeMask().unwrap());
            assert_eq!(watched.GetMaxDynamicObjectCount().unwrap(), theirs.GetMaxDynamicObjectCount().unwrap());
            // Anything but the spatial client is the host's, errors included.
            assert!(device.Activate::<IMMDevice>(CLSCTX(1), None).is_err());
            // Recording devices stay the host's own.
            let microphone = enumerator.GetDefaultAudioEndpoint(EDataFlow(1), ERole(0)).unwrap();
            let c: ISpatialAudioClient = microphone.Activate(CLSCTX(1), None).unwrap();
            assert_eq!(c.GetNativeStaticObjectTypeMask().unwrap().0.count_ones(), 8);
        }
    }
}
