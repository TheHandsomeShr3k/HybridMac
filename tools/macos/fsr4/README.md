# Native FSR 4 for WinMac

This optional adapter encodes the **FSR 4.1.2 INT8 Lite** temporal upscaler. On
Apple GPU family 10 (M5) it uses Metal Performance Primitives, on the families
7 to 9 (M1 to M4) the port's SIMD path. That one computes the same numbers and
takes longer. `WINMAC_FSR4_BACKEND=simd` takes it on an M5 too, to test it. It
also has to be set for `build.sh`, which then checks the shader of that path:
`fsr411_simd.metal`, which an M5 does not need. The adapter uses the community
[Metal port at v3.2](https://github.com/UzenUPoZiTiV4ik/fsr4-native-macos/tree/e9d12070dd9b81dc7ec1725368c71a4d3859a108),
its release crossover-v4.7, which WinMac installs from v0.1.8 on,
or [the native port at crossover-v4.8](https://github.com/pikandchute/fsr4-native-macos/tree/crossover-v4.8).
The adapter verifies each supported source tree separately. Each version
requires the matching graph revision: v3 for the first, v5 for the others.
`build.sh --check ROOT` only answers, with its exit code, whether the source
in ROOT is one of them.
AMD describes the upstream algorithm in
[FSR Upscaling](https://gpuopen.com/amd-fsr-upscaling/).
This is an experimental Apple Silicon integration. Optional lossy models and
image sharpening are outside the adapter; frame generation stays MetalFX's.

## Local build

Use macOS 26 or newer, an Apple chip, Xcode with the macOS SDK, Python 3
and Rosetta for the x86_64 bridge. Supply a trusted, prepared native runtime
with its model and matching compiled graphs in their original location.
A bare source checkout lacks the graph cache. The build hashes its source
inputs before compiling the header-only runtime. It adds fence synchronization
in a temporary copy and disables the runtime's graph-builder subprocesses.
The external installation remains untouched.

From the WinMac repository root, run the windowless functional test with

```sh
export WINMAC_FSR4_ROOT="$HOME/Library/Application Support/fsr4-native-macos"
WINMAC_FSR4=1 sh tools/macos/fsr4/smoke.sh
```

`WINMAC_BRIDGE_ARCH=arm64` tests the adapter of the ARM64 bridge instead,
which needs no Rosetta. Setup runs this test before it uses a runtime.

For the full bridge, set `WINMAC_BUILD_FSR4=1` when invoking
`tools/macos/metal-bridge.sh` with its usual output directory and Windows
compiler. Keep the same absolute `WINMAC_FSR4_ROOT` at build time and runtime.
The bridge process needs read access to that directory's `src` and `build`
subdirectories. Set `WINMAC_FSR4=1` or `WINMAC_FSR4=412` to opt in at runtime.
The default is off. No model or runtime installer runs from these scripts.

Build the optional bridge into its own folder. The native launcher uses it
when `WINMAC_FSR4=412` or `1` is requested. An explicit `BRIDGE_DIR` still
wins. The regular bridge remains available.

```sh
WINMAC_BUILD_FSR4=1 sh tools/macos/metal-bridge.sh target/metal-fsr4 \
    "$(brew --prefix)/bin/x86_64-w64-mingw32-gcc"
```

## Separate v4.8 installation

The launcher can pick a prepared v4.8 bridge for the Series X temporal
profile at 1920 × 1080. The regular FSR 4 Lite choice stays in the launcher.
The existing v3.2 adapter and external runtime remain available. Set
`WINMAC_FSR4_V48=0` in the advanced environment settings to use
the previous installation on the next launch. Explicit bridge, DLL and
runtime overrides take precedence.

A local v4.8 bundle lives in
`~/Library/Application Support/WinMac/FSR4-Lite-v4.8`.
It includes a source manifest, the original INT8 Lite model and
prepared v5 graphs. On the measured M5 path, Lite uses all pixels and
the original nine Gaussian weights. The optional 720p wide post-processing
kernel requires inverted depth, auto-exposure, low-resolution motion vectors
and a successful GPU layout check. The regular graph and MetalFX fallback
remain available. The runtime cannot start a graph compiler or installer.

To rebuild the bridge for an existing local bundle, run

~~~sh
export WINMAC_FSR4_ROOT="$HOME/Library/Application Support/WinMac/FSR4-Lite-v4.8"
WINMAC_FSR4=412 sh tools/macos/fsr4/smoke.sh
WINMAC_BUILD_FSR4=1 sh tools/macos/metal-bridge.sh target/metal-fsr4-v48 \
    "$(brew --prefix)/bin/x86_64-w64-mingw32-gcc"
unset WINMAC_FSR4_ROOT
~~~

## Series X at 1080p

Select **Play → Console profile → Series X** and **Output size → 1920 × 1080**.
On **Graphics → Upscaler**, select **FSR 4 Lite** or **MetalFX Temporal**.
The launcher remembers the selection for the next start. Both choices request
1280 × 720 input and 1920 × 1080 output on the supported build. Frame
generation, if you turn it on, takes the same depth and motion with either
choice. With other profiles or sizes the FSR selection uses the
standard temporal path. The optional bridge and the local model are required
for FSR. The scaling filter further down the page controls the final display
pass independently.

An output above 1920 × 1080 needs a runtime that has the parts for up to
3840 × 2160 (`fsr412_2160_…` and `fsr412_native_2160` in its `build` folder).
The window of `Start.command` looks for them and leaves FSR 4 grey without
them; MetalFX goes at every size. An output of 3840 × 2160 ran in the title
for a few minutes so far.

The original Series X path uses its own TAA2 resolve. A final MetalFX
spatial filter at display resolution supplies no depth or motion vectors.
An optional comparison mode selects the title's FidelityFX interface
when its capability flag is present. See the [LARP mode selection notes](https://github.com/larpcity/larp/commit/e6f4f6c478)
and [title profile](https://github.com/larpcity/larp/blob/3bb6c42728a1a07f23fb542ed3f57106caa5734a/crates/larp-game/src/hooks.rs#L1905-L1920).

Use the following variables together with the existing launcher settings.
The comparison requires the Series X console profile, a recognized title
build, a 1920×1080 display target and the Metal temporal provider.

```sh
export WINMAC_GPU=metal WINMAC_OUTPUT=1920x1080 WINMAC_CONSOLE=series-x
export WINMAC_FIDELITYFX_METALFX=temporal WINMAC_SERIES_X_TEMPORAL=1
export WINMAC_METALFX_FG=0
```

In this mode the render size is 1280×720, matching TAA2. It takes
precedence over the separate Balanced preset. Leave `WINMAC_FSR4` off
for MetalFX Temporal, or select `412` with the optional bridge built.
Unset `WINMAC_SERIES_X_TEMPORAL` to restore the usual route on next start.
The picker checks the profile at startup. Verify dimensions and actual
frame dispatches in the log. Provider registration alone proves neither.

The smoke test requires both graphs
`build/fsr412_1080_di1_lm1_jm0_cs0_ae0_o1_up0_pc1_v3` and
`build/fsr412_1080_di1_lm1_jm0_cs0_ae1_o1_up0_pc1_v3`, the native weights and
parameters in `build/fsr412_native_1080`, and the initializer recorded in
`bindings.json`. Its absolute path must resolve. A game needs its own matching
variant for the output tier, depth convention, motion-vector flags and exposure.
Metal compiles helper and neural shaders on the first frame and verifies the
MPP layout. That first frame can stall. Incomplete caches, invalid inputs or an
unsupported GPU return zero so the caller can use its existing scaler. An
asynchronous GPU failure disables this adapter for subsequent frames.

## Temporal contract

`build.sh ROOT OUTPUT.o` generates `winmac_fsr4.h` beside the object.
Link with libc++, Foundation, Metal and MetalFX. Both entry points encode
onto a retained, uncommitted command buffer. The caller submits it and
preserves queue order. Provide a fence if the bridge uses untracked textures.

* `winmac_fsr4_encode` takes the already configured MetalFX scaler and WinMac
  flags. A reactive mask requests the original path to preserve its effect.
* `winmac_fsr4_encode_frame` takes a stable stream identity, source textures
  and explicit metadata. Supply linear scene color before temporal filtering
  and before the HUD, matching depth with the correct reversed-Z flag, and
  signed motion vectors. The tested inputs are RGBA16Float, R32Float and
  RG16Float. Use a separate shader-writable RGBA16Float output. All textures
  are single-sample 2D with active content at the origin.
* Scaled motion is previous position minus current position in pixels, with
  positive Y down. Supply the actual projection jitter in input pixels,
  independently of whether it is present in motion. Pass the correct
  pre-exposure and either a 1×1 exposure texture, automatic exposure, or
  neutral exposure if the scene uses unity. The tested graphs use
  render-resolution motion without jitter, reversed depth and either manual
  or automatic exposure. When the game requests automatic exposure the
  adapter ignores the fallback's neutral 1×1 texture.
* The adapter stages floating-point HDR color in the runtime's region copy.
  An integer exponent check replaces non-finite channels with zero before
  exposure reduction and history updates. The original texture is read-only.
  RGBA16Float input uses RGBA16Float scratch. Other floating-point inputs
  use RGBA32Float. The same fence and barriers cover the region copy.
* Set reset for a camera cut. Call `winmac_fsr4_invalidate()` when a frame is
  skipped. Reset the original scaler's history when returning to it. One
  temporal stream is cached at a time.

An existing spatial upscale draw and its dimensions alone cannot establish
the temporal inputs. Verify depth, velocity, jitter and exposure at the scene
resolve before adding any draw-specific dispatch. The wrapper only processes
frames explicitly submitted by the bridge. Check for an encoded variant
ending in `int8-mpp` and a successful command completion when testing a title.

## Test coverage

On an Apple M5 Pro, the synthetic test produced six finite 1920×1080 outputs
from a 1280×720 input with dark and bright reference patches. Two direct
frames exercise a reset followed by history with alternating jitter. A third
uses the bridge's MetalFX entry with a separate stream. A fourth exercises
the automatic exposure graph (`ae1`) requested by the game, even when the
fallback uses a unit exposure texture. The fifth injects a pixel with
infinities and a NaN and verifies that the input is unchanged. The sixth
checks the following frame with history. The probe checks both patches and
initializes the destination to NaNs before each dispatch.
Deliberately invalid requests log fallback messages. A successful run ends in
`PASS`. The functional test establishes neither in-game routing nor a speedup.

v3.2 and v4.8 passed on that Mac, each with the adapter for both processors.
v4.7 was not at hand: its checksums and its layout follow from WinMac's own
`build.sh`, and nobody here has run it.

## Provenance

The port's [runtime header](https://github.com/UzenUPoZiTiV4ik/fsr4-native-macos/blob/e9d12070dd9b81dc7ec1725368c71a4d3859a108/src/fsr411_runtime.h)
and [Lite session loader](https://github.com/UzenUPoZiTiV4ik/fsr4-native-macos/blob/e9d12070dd9b81dc7ec1725368c71a4d3859a108/src/fsr412_session.inc)
carry MIT notices. Preserve applicable notices when distributing builds.
The `fsr411` namespace is shared by the port's 4.1.1 and 4.1.2 code. This
adapter explicitly selects the 4.1.2 Lite model and native backend.

The [upstream model importer](https://github.com/UzenUPoZiTiV4ik/fsr4-native-macos/blob/e9d12070dd9b81dc7ec1725368c71a4d3859a108/tools/fsr412_import_model.py)
identifies a separate AMD driver data source. The runtime verifies the
27,392-byte common Lite initializer against SHA-256
`4b9898da719dc2dca5dc45fd71dec5f80bdb9886a580fe3038af59efe637d55e`.
Check applicable rights separately for the driver data and generated graphs.
Keep the provider, weights, compiled shaders, generated objects and any game
content outside source control.
