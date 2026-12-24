// Clean, zero-slop native DualSense backend for WinMac Metal bridge (ABI 29, Call::DualSense = 24).
//
// Design guarantees:
// 1. Zero wakeups when unplugged: GCControllerDidConnect/DisconnectNotification drives a dedicated
//    serial dispatch queue; the 120 Hz poll/haptics timer stays dispatch_suspend()ed while no
//    DualSense is attached (0% CPU, 0 main-queue wakeups unplugged).
// 2. Zero main-queue contention: tick, CoreHaptics parameter updates, and adaptive trigger writes
//    run on ds_queue (QOS_CLASS_USER_INITIATED); app focus is tracked via NSApplication active
//    notifications into an _Atomic int (never calling NSApp.isActive from background threads).
// 3. Strictly typed 4-opcode ABI (88-byte wm_dualsense_args):
//      op 0 = poll latest snapshot
//      op 1 = set 4-motor rumble (low, high, left trigger, right trigger in 0..1)
//      op 2 = shutdown (stops haptics/triggers, suspends/cancels timer cleanly)
//      op 3 = lightbar RGB (flags bit 0) / baseline adaptive-trigger resistance (flags bit 1)
//    Zero UB pointer type-punning; unknown opcodes cleanly return ok = 0.
// 4. Atomic ds_stopped + ds_life_lock guard: late calls after shutdown never race init or touch
//    torn-down state.
// 5. No detours in the title, no CoreAudio volume daemon, no raw IOHID USB-audio hacks.

#import <AppKit/AppKit.h>
#import <CoreHaptics/CoreHaptics.h>
#import <Foundation/Foundation.h>
#import <GameController/GameController.h>
#include <math.h>
#include <os/lock.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

typedef uint32_t NTSTATUS;
typedef uint64_t u64;

// Must match crates/winmac-gpu/src/metal/bridge.rs::DualSenseArgs byte-for-byte.
typedef struct {
    u64      op;
    u64      connected;
    u64      buttons;
    float    left_trigger;
    float    right_trigger;
    float    left_x;
    float    left_y;
    float    right_x;
    float    right_y;
    float    motor_low;
    float    motor_high;
    float    motor_lt;
    float    motor_rt;
    float    light_r;
    float    light_g;
    float    light_b;
    uint32_t flags;
    uint32_t seq;
    uint32_t ok;
} wm_dualsense_args;

_Static_assert(sizeof(wm_dualsense_args) == 88, "DualSenseArgs ABI mismatch");

enum {
    DS_OP_POLL     = 0,
    DS_OP_RUMBLE   = 1,
    DS_OP_SHUTDOWN = 2,
    DS_OP_CONFIG   = 3,
};

enum {
    DS_CFG_LIGHT  = 1u << 0,
    DS_CFG_RESIST = 1u << 1,
};

// GameInput 14-bit button mask (crates/winmac-hle/src/modules/gameinput.rs).
enum {
    DS_BTN_MENU           = 1u << 0,
    DS_BTN_VIEW           = 1u << 1,
    DS_BTN_A              = 1u << 2,
    DS_BTN_B              = 1u << 3,
    DS_BTN_X              = 1u << 4,
    DS_BTN_Y              = 1u << 5,
    DS_BTN_UP             = 1u << 6,
    DS_BTN_DOWN           = 1u << 7,
    DS_BTN_LEFT           = 1u << 8,
    DS_BTN_RIGHT          = 1u << 9,
    DS_BTN_LEFT_SHOULDER  = 1u << 10,
    DS_BTN_RIGHT_SHOULDER = 1u << 11,
    DS_BTN_LEFT_STICK     = 1u << 12,
    DS_BTN_RIGHT_STICK    = 1u << 13,
};

@interface WinMacDSHapticChannel : NSObject
@property (nonatomic, strong) CHHapticEngine *engine;
@property (nonatomic, strong) id<CHHapticAdvancedPatternPlayer> player;
@property (nonatomic, assign) float sharpness;
@property (nonatomic, assign) float lastLevel;
@property (nonatomic, assign) BOOL started;
@property (nonatomic, assign) BOOL playing;
@property (nonatomic, assign) BOOL needsRestart;
@end

@implementation WinMacDSHapticChannel
@end

static os_unfair_lock ds_lock = OS_UNFAIR_LOCK_INIT;
static os_unfair_lock ds_life_lock = OS_UNFAIR_LOCK_INIT;
static _Atomic int    ds_inited_fast = 0;
static _Atomic int    ds_stopped = 0;
static _Atomic int    ds_app_active = 1;
static BOOL           ds_initialized = NO;

// Shared state guarded by ds_lock (read/written by Wine threads and ds_queue).
static uint64_t ds_connected = 0;
static uint64_t ds_buttons = 0;
static float    ds_lt = 0.0f, ds_rt = 0.0f;
static float    ds_lx = 0.0f, ds_ly = 0.0f, ds_rx = 0.0f, ds_ry = 0.0f;
static uint32_t ds_seq = 0;

static float ds_want_low = 0.0f, ds_want_high = 0.0f;
static float ds_want_lt = 0.0f, ds_want_rt = 0.0f;
static float ds_base_resist_lt = 0.0f, ds_base_resist_rt = 0.0f;
static int   ds_motors_dirty = 0;

static float ds_light_r = 0.0f, ds_light_g = 0.0f, ds_light_b = 0.0f;
static int   ds_light_set = 0;
static int   ds_light_dirty = 0;

// State owned exclusively by ds_queue.
static dispatch_queue_t        ds_queue = nil;
static dispatch_source_t       ds_timer = nil;
static BOOL                    ds_timer_running = NO;
static BOOL                    ds_timer_cancelled = NO;
static GCController           *ds_controller = nil;
static BOOL                    ds_split_haptics = NO;
static WinMacDSHapticChannel  *ds_ch_left = nil;
static WinMacDSHapticChannel  *ds_ch_right = nil;
static int                     ds_last_lt_mode = -1; // -1=unknown, 0=off, 1=vib, 2=resist
static int                     ds_last_rt_mode = -1;
static float                   ds_last_lt_val = -1.0f;
static float                   ds_last_rt_val = -1.0f;

static id ds_obs_connect = nil;
static id ds_obs_disconnect = nil;
static id ds_obs_active = nil;
static id ds_obs_resign = nil;
static id ds_obs_sleep = nil;

static inline float ds_clamp01(float v)
{
    if (!(v >= 0.0f)) return 0.0f;
    return v > 1.0f ? 1.0f : v;
}

static inline float ds_clamp_axis(float v)
{
    if (!(v >= -1.0f)) return (v < -1.0f) ? -1.0f : 0.0f;
    return v > 1.0f ? 1.0f : v;
}

static void ds_timer_set_running(BOOL want)
{
    if (!ds_timer || ds_timer_cancelled) return;
    if (want && !ds_timer_running) {
        ds_timer_running = YES;
        dispatch_resume(ds_timer);
    } else if (!want && ds_timer_running) {
        ds_timer_running = NO;
        dispatch_suspend(ds_timer);
    }
}

static void ds_haptic_teardown(WinMacDSHapticChannel *ch)
{
    if (!ch) return;
    CHHapticEngine *closing_engine = ch.engine;
    id<CHHapticAdvancedPatternPlayer> closing_player = ch.player;
    ch.engine = nil;
    ch.player = nil;
    ch.started = NO;
    ch.playing = NO;
    ch.needsRestart = NO;
    ch.lastLevel = 0.0f;

    if (closing_player) {
        NSError *err = nil;
        [closing_player stopAtTime:CHHapticTimeImmediate error:&err];
    }
    if (closing_engine) {
        closing_engine.resetHandler = ^{};
        closing_engine.stoppedHandler = ^(CHHapticEngineStoppedReason reason) { (void)reason; };
        // Retain engine & player until completion fires so CoreHaptics never hits -4810.
        [closing_engine stopWithCompletionHandler:^(NSError *err) {
            (void)err;
            (void)closing_engine;
            (void)closing_player;
        }];
    }
}

static BOOL ds_haptic_setup(WinMacDSHapticChannel *ch, GCController *c,
                            GCHapticsLocality locality, float sharpness)
{
    ds_haptic_teardown(ch);
    ch.sharpness = sharpness;
    if (!c.haptics) return NO;
    CHHapticEngine *engine = [c.haptics createEngineWithLocality:locality];
    if (!engine) return NO;
    engine.playsHapticsOnly = YES;
    engine.autoShutdownEnabled = NO;

    __weak WinMacDSHapticChannel *weak_ch = ch;
    engine.resetHandler = ^{
        dispatch_queue_t q = ds_queue;
        if (q && !atomic_load_explicit(&ds_stopped, memory_order_acquire)) {
            dispatch_async(q, ^{
                if (atomic_load_explicit(&ds_stopped, memory_order_acquire)) return;
                WinMacDSHapticChannel *strong_ch = weak_ch;
                if (!strong_ch) return;
                strong_ch.started = NO;
                strong_ch.playing = NO;
                strong_ch.needsRestart = YES;
            });
        }
    };
    engine.stoppedHandler = ^(CHHapticEngineStoppedReason reason) {
        (void)reason;
        dispatch_queue_t q = ds_queue;
        if (q && !atomic_load_explicit(&ds_stopped, memory_order_acquire)) {
            dispatch_async(q, ^{
                if (atomic_load_explicit(&ds_stopped, memory_order_acquire)) return;
                WinMacDSHapticChannel *strong_ch = weak_ch;
                if (!strong_ch) return;
                strong_ch.started = NO;
                strong_ch.playing = NO;
                strong_ch.needsRestart = YES;
            });
        }
    };

    CHHapticEventParameter *intensity = [[CHHapticEventParameter alloc]
        initWithParameterID:CHHapticEventParameterIDHapticIntensity value:1.0f];
    CHHapticEventParameter *sharp = [[CHHapticEventParameter alloc]
        initWithParameterID:CHHapticEventParameterIDHapticSharpness value:sharpness];
    CHHapticEvent *ev = [[CHHapticEvent alloc]
        initWithEventType:CHHapticEventTypeHapticContinuous
               parameters:@[intensity, sharp]
             relativeTime:0.0
                 duration:30.0];
    NSError *err = nil;
    CHHapticPattern *pat = [[CHHapticPattern alloc] initWithEvents:@[ev] parameters:@[] error:&err];
    if (!pat) return NO;
    id<CHHapticAdvancedPatternPlayer> player = [engine createAdvancedPlayerWithPattern:pat error:&err];
    if (!player) return NO;
    player.loopEnabled = YES;

    ch.engine = engine;
    ch.player = player;
    ch.lastLevel = 0.0f;
    return YES;
}

static void ds_haptic_apply(WinMacDSHapticChannel *ch, float level)
{
    if (!ch || !ch.engine || !ch.player) return;
    if (level <= 0.005f) {
        if (ch.playing) {
            NSError *err = nil;
            [ch.player stopAtTime:CHHapticTimeImmediate error:&err];
            ch.playing = NO;
            ch.lastLevel = 0.0f;
        }
        return;
    }

    NSError *err = nil;
    if (!ch.started || ch.needsRestart) {
        if (![ch.engine startAndReturnError:&err]) {
            return;
        }
        ch.started = YES;
        ch.needsRestart = NO;
        ch.playing = NO;
    }
    if (!ch.playing) {
        if (![ch.player startAtTime:CHHapticTimeImmediate error:&err]) {
            ch.started = NO;
            return;
        }
        ch.playing = YES;
        ch.lastLevel = -1.0f;
    }
    if (fabsf(level - ch.lastLevel) > 0.01f) {
        CHHapticDynamicParameter *param = [[CHHapticDynamicParameter alloc]
            initWithParameterID:CHHapticDynamicParameterIDHapticIntensityControl
                          value:level
                   relativeTime:0.0];
        if ([ch.player sendParameters:@[param] atTime:CHHapticTimeImmediate error:&err]) {
            ch.lastLevel = level;
        }
    }
}

static void ds_trigger_apply(GCDualSenseAdaptiveTrigger *trig, float vib, float resist,
                             int *last_mode, float *last_val)
{
    if (!trig) return;
    if (vib > 0.01f) {
        if (*last_mode != 1 || fabsf(vib - *last_val) > 0.015f) {
            [trig setModeVibrationWithStartPosition:0.05f amplitude:vib frequency:0.35f];
            *last_mode = 1;
            *last_val = vib;
        }
    } else if (resist > 0.01f) {
        if (*last_mode != 2 || fabsf(resist - *last_val) > 0.015f) {
            [trig setModeFeedbackWithStartPosition:0.15f resistiveStrength:resist];
            *last_mode = 2;
            *last_val = resist;
        }
    } else if (*last_mode != 0) {
        [trig setModeOff];
        *last_mode = 0;
        *last_val = 0.0f;
    }
}

static void ds_clear_outputs_on_queue(void)
{
    if (atomic_load_explicit(&ds_stopped, memory_order_acquire)) return;
    ds_haptic_apply(ds_ch_left, 0.0f);
    ds_haptic_apply(ds_ch_right, 0.0f);
    if (ds_controller && [ds_controller.extendedGamepad isKindOfClass:[GCDualSenseGamepad class]]) {
        GCDualSenseGamepad *gp = (GCDualSenseGamepad *)ds_controller.extendedGamepad;
        ds_trigger_apply(gp.leftTrigger, 0.0f, 0.0f, &ds_last_lt_mode, &ds_last_lt_val);
        ds_trigger_apply(gp.rightTrigger, 0.0f, 0.0f, &ds_last_rt_mode, &ds_last_rt_val);
    }
}

static void ds_detach_on_queue(void)
{
    if (ds_controller && [ds_controller.extendedGamepad isKindOfClass:[GCDualSenseGamepad class]]) {
        GCDualSenseGamepad *gp = (GCDualSenseGamepad *)ds_controller.extendedGamepad;
        [gp.leftTrigger setModeOff];
        [gp.rightTrigger setModeOff];
    }
    ds_haptic_teardown(ds_ch_left);
    ds_haptic_teardown(ds_ch_right);
    ds_controller = nil;
    ds_split_haptics = NO;
    ds_last_lt_mode = -1;
    ds_last_rt_mode = -1;
    ds_last_lt_val = -1.0f;
    ds_last_rt_val = -1.0f;

    os_unfair_lock_lock(&ds_lock);
    ds_connected = 0;
    ds_buttons = 0;
    ds_lt = ds_rt = ds_lx = ds_ly = ds_rx = ds_ry = 0.0f;
    ds_want_low = ds_want_high = ds_want_lt = ds_want_rt = 0.0f;
    ds_motors_dirty = 0;
    ds_seq++;
    os_unfair_lock_unlock(&ds_lock);

    // Zero wakeups when no DualSense is attached.
    ds_timer_set_running(NO);
}

static void ds_attach_on_queue(GCController *c)
{
    if (atomic_load_explicit(&ds_stopped, memory_order_acquire)) return;
    if (!c || ![c.extendedGamepad isKindOfClass:[GCDualSenseGamepad class]]) return;
    if (ds_controller == c) return;
    ds_detach_on_queue();

    if (!ds_ch_left)  ds_ch_left  = [WinMacDSHapticChannel new];
    if (!ds_ch_right) ds_ch_right = [WinMacDSHapticChannel new];

    ds_controller = c;
    c.handlerQueue = ds_queue;

    NSSet<GCHapticsLocality> *locs = c.haptics ? c.haptics.supportedLocalities : nil;
    if (locs && [locs containsObject:GCHapticsLocalityLeftHandle] &&
        [locs containsObject:GCHapticsLocalityRightHandle]) {
        BOOL ok_l = ds_haptic_setup(ds_ch_left, c, GCHapticsLocalityLeftHandle, 0.15f);
        BOOL ok_r = ds_haptic_setup(ds_ch_right, c, GCHapticsLocalityRightHandle, 0.85f);
        ds_split_haptics = (ok_l && ok_r);
        if (!ds_split_haptics) {
            ds_haptic_teardown(ds_ch_left);
            ds_haptic_teardown(ds_ch_right);
        }
    }
    if (!ds_split_haptics && c.haptics) {
        GCHapticsLocality loc = (locs && [locs containsObject:GCHapticsLocalityHandles])
            ? GCHapticsLocalityHandles
            : GCHapticsLocalityDefault;
        ds_haptic_setup(ds_ch_left, c, loc, 0.45f);
    }

    os_unfair_lock_lock(&ds_lock);
    ds_connected = 1;
    if (ds_light_set) ds_light_dirty = 1;
    ds_motors_dirty = 1;
    ds_seq++;
    os_unfair_lock_unlock(&ds_lock);

    fprintf(stderr, "winmac_metal: native DualSense connected (%s, split_haptics=%d)\n",
            c.vendorName ? c.vendorName.UTF8String : "DualSense", (int)ds_split_haptics);
    ds_timer_set_running(YES);
}

static void ds_scan_on_queue(void)
{
    if (atomic_load_explicit(&ds_stopped, memory_order_acquire)) return;
    if (ds_controller) {
        BOOL still_present = NO;
        for (GCController *c in [GCController controllers]) {
            if (c == ds_controller) { still_present = YES; break; }
        }
        if (!still_present) ds_detach_on_queue();
    }
    if (!ds_controller) {
        for (GCController *c in [GCController controllers]) {
            if ([c.extendedGamepad isKindOfClass:[GCDualSenseGamepad class]]) {
                ds_attach_on_queue(c);
                break;
            }
        }
    }
}

static void ds_tick_on_queue(void)
{
    if (atomic_load_explicit(&ds_stopped, memory_order_acquire) || !ds_controller) {
        ds_timer_set_running(NO);
        return;
    }
    if (![ds_controller.extendedGamepad isKindOfClass:[GCDualSenseGamepad class]]) {
        ds_detach_on_queue();
        return;
    }

    BOOL active = atomic_load_explicit(&ds_app_active, memory_order_relaxed) != 0;
    GCDualSenseGamepad *gp = (GCDualSenseGamepad *)ds_controller.extendedGamepad;

    uint64_t btns = 0;
    float lt = 0.0f, rt = 0.0f, lx = 0.0f, ly = 0.0f, rx = 0.0f, ry = 0.0f;
    if (active) {
        if (gp.buttonMenu.pressed)                                  btns |= DS_BTN_MENU;
        if (gp.buttonOptions.pressed || gp.touchpadButton.pressed)  btns |= DS_BTN_VIEW;
        if (gp.buttonA.pressed)                                     btns |= DS_BTN_A;
        if (gp.buttonB.pressed)                                     btns |= DS_BTN_B;
        if (gp.buttonX.pressed)                                     btns |= DS_BTN_X;
        if (gp.buttonY.pressed)                                     btns |= DS_BTN_Y;
        if (gp.dpad.up.pressed)                                     btns |= DS_BTN_UP;
        if (gp.dpad.down.pressed)                                   btns |= DS_BTN_DOWN;
        if (gp.dpad.left.pressed)                                   btns |= DS_BTN_LEFT;
        if (gp.dpad.right.pressed)                                  btns |= DS_BTN_RIGHT;
        if (gp.leftShoulder.pressed)                                btns |= DS_BTN_LEFT_SHOULDER;
        if (gp.rightShoulder.pressed)                               btns |= DS_BTN_RIGHT_SHOULDER;
        if (gp.leftThumbstickButton.pressed)                        btns |= DS_BTN_LEFT_STICK;
        if (gp.rightThumbstickButton.pressed)                       btns |= DS_BTN_RIGHT_STICK;

        lt = ds_clamp01(gp.leftTrigger.value);
        rt = ds_clamp01(gp.rightTrigger.value);
        lx = ds_clamp_axis(gp.leftThumbstick.xAxis.value);
        ly = ds_clamp_axis(gp.leftThumbstick.yAxis.value);
        rx = ds_clamp_axis(gp.rightThumbstick.xAxis.value);
        ry = ds_clamp_axis(gp.rightThumbstick.yAxis.value);
    }

    float low = 0.0f, high = 0.0f, mlt = 0.0f, mrt = 0.0f;
    float rlt = 0.0f, rrt = 0.0f;
    float lr = 0.0f, lg = 0.0f, lb = 0.0f;
    int apply_motors = 0, apply_light = 0;

    os_unfair_lock_lock(&ds_lock);
    ds_connected = 1;
    ds_buttons = btns;
    ds_lt = lt; ds_rt = rt;
    ds_lx = lx; ds_ly = ly; ds_rx = rx; ds_ry = ry;
    ds_seq++;
    if (ds_motors_dirty || !active) {
        low = active ? ds_want_low : 0.0f;
        high = active ? ds_want_high : 0.0f;
        mlt = active ? ds_want_lt : 0.0f;
        mrt = active ? ds_want_rt : 0.0f;
        rlt = active ? ds_base_resist_lt : 0.0f;
        rrt = active ? ds_base_resist_rt : 0.0f;
        ds_motors_dirty = 0;
        apply_motors = 1;
    }
    if (ds_light_dirty && ds_light_set) {
        lr = ds_light_r; lg = ds_light_g; lb = ds_light_b;
        ds_light_dirty = 0;
        apply_light = 1;
    }
    os_unfair_lock_unlock(&ds_lock);

    if (apply_motors) {
        if (ds_split_haptics) {
            ds_haptic_apply(ds_ch_left, low);
            ds_haptic_apply(ds_ch_right, high);
        } else {
            ds_haptic_apply(ds_ch_left, fmaxf(low, high));
        }
        ds_trigger_apply(gp.leftTrigger, mlt, rlt, &ds_last_lt_mode, &ds_last_lt_val);
        ds_trigger_apply(gp.rightTrigger, mrt, rrt, &ds_last_rt_mode, &ds_last_rt_val);
    }
    if (apply_light && ds_controller.light) {
        ds_controller.light.color = [[GCColor alloc] initWithRed:lr green:lg blue:lb];
    }
}

static BOOL ds_ensure_init(void)
{
    if (atomic_load_explicit(&ds_inited_fast, memory_order_acquire)) {
        return !atomic_load_explicit(&ds_stopped, memory_order_acquire);
    }
    os_unfair_lock_lock(&ds_life_lock);
    if (atomic_load_explicit(&ds_stopped, memory_order_acquire)) {
        os_unfair_lock_unlock(&ds_life_lock);
        return NO;
    }
    if (!ds_initialized) {
        dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_qos_class(
            DISPATCH_QUEUE_SERIAL, QOS_CLASS_USER_INITIATED, 0);
        ds_queue = dispatch_queue_create("winmac.dualsense", attr);

        // Start timer SUSPENDED — zero wakeups until a DualSense connects.
        ds_timer = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, ds_queue);
        dispatch_source_set_timer(ds_timer, DISPATCH_TIME_NOW,
                                  NSEC_PER_SEC / 120, NSEC_PER_MSEC);
        dispatch_source_set_event_handler(ds_timer, ^{
            @autoreleasepool { ds_tick_on_queue(); }
        });

        NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
        ds_obs_connect = [nc addObserverForName:GCControllerDidConnectNotification
                                         object:nil
                                          queue:nil
                                     usingBlock:^(NSNotification *note) {
            GCController *c = [note.object isKindOfClass:[GCController class]] ? note.object : nil;
            dispatch_queue_t q = ds_queue;
            if (q && !atomic_load_explicit(&ds_stopped, memory_order_acquire)) {
                dispatch_async(q, ^{
                    @autoreleasepool {
                        if (c && [c.extendedGamepad isKindOfClass:[GCDualSenseGamepad class]] && !ds_controller) {
                            ds_attach_on_queue(c);
                        } else {
                            ds_scan_on_queue();
                        }
                    }
                });
            }
        }];
        ds_obs_disconnect = [nc addObserverForName:GCControllerDidDisconnectNotification
                                            object:nil
                                             queue:nil
                                        usingBlock:^(NSNotification *note) {
            GCController *c = [note.object isKindOfClass:[GCController class]] ? note.object : nil;
            dispatch_queue_t q = ds_queue;
            if (q && !atomic_load_explicit(&ds_stopped, memory_order_acquire)) {
                dispatch_async(q, ^{
                    @autoreleasepool {
                        if (atomic_load_explicit(&ds_stopped, memory_order_acquire)) return;
                        if (!c || c == ds_controller) {
                            ds_detach_on_queue();
                            ds_scan_on_queue();
                        }
                    }
                });
            }
        }];
        ds_obs_active = [nc addObserverForName:NSApplicationDidBecomeActiveNotification
                                        object:nil
                                         queue:nil
                                    usingBlock:^(NSNotification *note) {
            (void)note;
            atomic_store_explicit(&ds_app_active, 1, memory_order_relaxed);
            os_unfair_lock_lock(&ds_lock);
            ds_motors_dirty = 1;
            os_unfair_lock_unlock(&ds_lock);
        }];
        ds_obs_resign = [nc addObserverForName:NSApplicationDidResignActiveNotification
                                        object:nil
                                         queue:nil
                                    usingBlock:^(NSNotification *note) {
            (void)note;
            atomic_store_explicit(&ds_app_active, 0, memory_order_relaxed);
            dispatch_queue_t q = ds_queue;
            if (q && !atomic_load_explicit(&ds_stopped, memory_order_acquire)) {
                dispatch_async(q, ^{
                    @autoreleasepool { ds_clear_outputs_on_queue(); }
                });
            }
        }];
        NSNotificationCenter *wc = [[NSWorkspace sharedWorkspace] notificationCenter];
        ds_obs_sleep = [wc addObserverForName:NSWorkspaceWillSleepNotification
                                       object:nil
                                        queue:nil
                                   usingBlock:^(NSNotification *note) {
            (void)note;
            dispatch_queue_t q = ds_queue;
            if (q && !atomic_load_explicit(&ds_stopped, memory_order_acquire)) {
                dispatch_async(q, ^{
                    @autoreleasepool { ds_clear_outputs_on_queue(); }
                });
            }
        }];

        ds_initialized = YES;
        atomic_store_explicit(&ds_inited_fast, 1, memory_order_release);

        // One-shot non-blocking main-queue read of initial focus state + initial controller scan.
        dispatch_async(dispatch_get_main_queue(), ^{
            if (!atomic_load_explicit(&ds_stopped, memory_order_acquire)) {
                atomic_store_explicit(&ds_app_active, (NSApp && !NSApp.isActive) ? 0 : 1,
                                      memory_order_relaxed);
            }
        });
        dispatch_async(ds_queue, ^{
            @autoreleasepool { ds_scan_on_queue(); }
        });
    }
    os_unfair_lock_unlock(&ds_life_lock);
    return YES;
}

NTSTATUS wm_dualsense_call(void *p)
{
    wm_dualsense_args *a = (wm_dualsense_args *)p;
    if (!a) return 0;

    // Fix #4: atomic stopped guard at entry prevents late calls after shutdown
    // from re-initializing or touching torn-down state.
    if (atomic_load_explicit(&ds_stopped, memory_order_acquire)) {
        a->connected = 0;
        a->ok = 0;
        return 0;
    }

    if (a->op == DS_OP_SHUTDOWN) {
        os_unfair_lock_lock(&ds_life_lock);
        int already = atomic_exchange_explicit(&ds_stopped, 1, memory_order_acq_rel);
        dispatch_queue_t q = ds_queue;
        BOOL was_inited = ds_initialized;
        ds_initialized = NO;
        os_unfair_lock_unlock(&ds_life_lock);

        if (already == 0 && was_inited && q) {
            dispatch_sync(q, ^{
                @autoreleasepool {
                    NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
                    if (ds_obs_connect)    { [nc removeObserver:ds_obs_connect];    ds_obs_connect = nil; }
                    if (ds_obs_disconnect) { [nc removeObserver:ds_obs_disconnect]; ds_obs_disconnect = nil; }
                    if (ds_obs_active)     { [nc removeObserver:ds_obs_active];     ds_obs_active = nil; }
                    if (ds_obs_resign)     { [nc removeObserver:ds_obs_resign];     ds_obs_resign = nil; }
                    if (ds_obs_sleep) {
                        [[[NSWorkspace sharedWorkspace] notificationCenter] removeObserver:ds_obs_sleep];
                        ds_obs_sleep = nil;
                    }
                    ds_detach_on_queue();
                    if (ds_timer && !ds_timer_cancelled) {
                        // macOS requires resuming a suspended dispatch source before cancelling.
                        if (!ds_timer_running) {
                            ds_timer_running = YES;
                            dispatch_resume(ds_timer);
                        }
                        ds_timer_cancelled = YES;
                        dispatch_source_cancel(ds_timer);
                        ds_timer = nil;
                    }
                    ds_ch_left = nil;
                    ds_ch_right = nil;
                }
            });
        }
        a->connected = 0;
        a->ok = 1;
        return 0;
    }

    if (!ds_ensure_init()) {
        a->connected = 0;
        a->ok = 0;
        return 0;
    }

    switch (a->op) {
    case DS_OP_POLL:
        os_unfair_lock_lock(&ds_lock);
        a->connected     = ds_connected;
        a->buttons       = ds_buttons;
        a->left_trigger  = ds_lt;
        a->right_trigger = ds_rt;
        a->left_x        = ds_lx;
        a->left_y        = ds_ly;
        a->right_x       = ds_rx;
        a->right_y       = ds_ry;
        a->seq           = ds_seq;
        os_unfair_lock_unlock(&ds_lock);
        a->ok = 1;
        return 0;

    case DS_OP_RUMBLE:
        os_unfair_lock_lock(&ds_lock);
        ds_want_low  = ds_clamp01(a->motor_low);
        ds_want_high = ds_clamp01(a->motor_high);
        ds_want_lt   = ds_clamp01(a->motor_lt);
        ds_want_rt   = ds_clamp01(a->motor_rt);
        ds_motors_dirty = 1;
        a->connected = ds_connected;
        os_unfair_lock_unlock(&ds_lock);
        a->ok = 1;
        return 0;

    case DS_OP_CONFIG:
        os_unfair_lock_lock(&ds_lock);
        if (a->flags & DS_CFG_LIGHT) {
            ds_light_r = ds_clamp01(a->light_r);
            ds_light_g = ds_clamp01(a->light_g);
            ds_light_b = ds_clamp01(a->light_b);
            ds_light_set = 1;
            ds_light_dirty = 1;
        }
        if (a->flags & DS_CFG_RESIST) {
            ds_base_resist_lt = ds_clamp01(a->motor_lt);
            ds_base_resist_rt = ds_clamp01(a->motor_rt);
            ds_motors_dirty = 1;
        }
        a->connected = ds_connected;
        os_unfair_lock_unlock(&ds_lock);
        a->ok = 1;
        return 0;

    default:
        a->connected = 0;
        a->ok = 0;
        return 0;
    }
}
