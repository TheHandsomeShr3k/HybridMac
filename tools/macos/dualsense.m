// Native DualSense backend for the WinMac Metal bridge (ABI 29, Call::DualSense = 24), and on request the one for every
// other controller macOS knows: DualShock 4, Xbox and whatever else has a gamepad's profile (GCExtendedGamepad).
//
// 1. One serial queue (ds_queue) owns the input: which controller is read, and its 120 Hz reading. Nothing on it waits
//    for the system. Rumble, triggers and light are requests to the system's controller service, and one about a
//    controller that has just gone may never be answered. So each connection has a queue of its own for them
//    (WinMacDSOutputs), and the list of controllers is read on another (ds_list_queue): a request that never returns
//    costs that connection its rumble, and no input, neither now nor after the next connect.
// 2. Which controller: ds_pads holds every one the system has named, by its connect notification or in
//    [GCController controllers], until it leaves. Notifications act at once. The list is looked at every 100 ms for
//    three seconds after each of them, and once a second otherwise. So a notification that is missing, comes in another
//    order or names another object, the same object coming back, and a DualSense that gets its profile only later all
//    end with the right controller read. Where two are there, the one that is used is read, and before that a DualSense.
//    (tools/macos/tests/dualsense.sh tries all of it with stand-ins.)
// 3. A controller that is back within 400 ms (a cable plugged in: Bluetooth goes, USB comes) never leaves for the title;
//    it is at rest in between. One that only lies beside it, on a charger perhaps, does not take its place: the title is
//    told that the controller is gone, and can pause, until somebody uses the other one or the first is back. (Only with
//    bit 1 of op 0, below. Without it a second DualSense takes over at once, as it always did.)
// 4. The title gets the controller at rest while its app is not active. AppKit's notifications say so, and it is asked
//    again on the main queue at every connect, and twice a second while the answer is no: a notification that never
//    came must not silence the controller for good. One of another kind than a DualSense is at rest also until somebody
//    uses it: what macOS takes for a gamepad may be a throttle, with an axis at its end (ds_note).
// 5. Strictly typed 5-opcode ABI (88-byte wm_dualsense_args):
//      op 0 = poll latest snapshot; flags bit 0: any controller with a gamepad's profile will do, from then on, and
//             none is read once nobody has asked for DS_IDLE_MS; bit 1: the same for good, asked for or not; bit 3:
//             whoever presses Share or a paddle uses that controller. Back come in flags from bit 8 on what it is
//             (DS_KIND_*), and in buttons from bit 32 on the buttons that the title's pad has no place for (DS_MORE_*)
//      op 1 = set 4-motor rumble (low, high, left trigger, right trigger in 0..1)
//      op 2 = shutdown (stops haptics/triggers and the timer, in bounded time; final)
//      op 3 = lightbar RGB (flags bit 0) / baseline adaptive-trigger resistance (flags bit 1)
//      op 4 = what L2 (connected) and R2 (buttons) of a DualSense do, one word each (ds_word), 0 for nothing. It counts
//             for DS_SAID_MS: who wants it for longer says it again. So no trigger stays hard when nobody says anything
//             any more, and with another controller, in the background and at the end it is over at once.
//    Zero UB pointer type-punning; unknown opcodes cleanly return ok = 0.
// 6. No detours in the title, no CoreAudio volume daemon, no raw IOHID USB-audio hacks.

#import <AppKit/AppKit.h>
#import <CoreHaptics/CoreHaptics.h>
#import <Foundation/Foundation.h>
#import <GameController/GameController.h>
#include <math.h>
#include <os/lock.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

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
    DS_OP_TRIGGERS = 4,
};

enum {
    DS_POLL_ANY   = 1u << 0,    // of op 0
    DS_POLL_EVERY = 1u << 1,
    DS_POLL_NOW   = 1u << 2,
    DS_POLL_MORE  = 1u << 3,
    DS_CFG_LIGHT  = 1u << 0,    // of op 3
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
    DS_BTN_DPAD           = DS_BTN_UP | DS_BTN_DOWN | DS_BTN_LEFT | DS_BTN_RIGHT,
};

// More of a controller's buttons (crates/winmac-hle/src/modules/gameinput_padmap.rs, Extra). View is one of the first two,
// or both; the others do nothing unless somebody has given them something to do.
#define DS_MORE_CREATE   (1ull << 32)
#define DS_MORE_TOUCHPAD (1ull << 33)
#define DS_MORE_SHARE    (1ull << 34)
#define DS_MORE_PADDLE_1 (1ull << 35)       // and three more after it
enum { DS_EXTRAS = 5 };                     // Share and the four paddles

// What a controller is (gameinput_padmap.rs, Kind).
enum { DS_KIND_DUALSENSE = 1, DS_KIND_DUALSHOCK4, DS_KIND_XBOX, DS_KIND_NINTENDO, DS_KIND_OTHER };

// Times in milliseconds.
#ifndef DS_EVENT
#define DS_EVENT 30000          // ms, the longest a haptic event may be. A test has a shorter one
#endif
enum {
    DS_LOOK_MS     = 1000,  // from one look at the list to the next
    DS_LOOK_FAST   = 100,   // the same while things settle
    DS_SETTLE_MS   = 3000,  // how long that is after a connect or disconnect
    DS_GRACE_MS    = 400,   // back within this: it never left for the title
    DS_MISSING_MS  = 80,    // not in the list for this long: it is gone
    DS_LEFT_MS     = 1000,  // still in the list this long after its disconnect: it is there again
    DS_SWITCH_MS   = 250,   // the one that is read has not been used for this long and another is: read that one
    DS_REST_MS     = 400,   // a new one that macOS only calls a HID device: this long an axis that jumps is one at rest
    DS_IDLE_MS     = 2000,  // any controller will do, and nobody has asked for it this long: it is not read
    DS_FOCUS_MS    = 500,   // from one question whether the app is active again to the next
    DS_REMAKE_MS   = 1000,  // from one try to get rumble out of the system to the next
    DS_HUNG_MS     = 2000,  // no answer about rumble or light for this long: say so once
    DS_SHUTDOWN_MS = 500,   // the longest wait at shutdown
    DS_SAID_MS     = 250,   // what the triggers do is over when nobody has said it again for this long
    DS_ANSWER_MS   = 150,   // so long after an effect the controller says that it does it (measured: 19 ms)
    DS_ASKS        = 3,     // this many effects without an answer, and the log says so
    DS_ANEW_MS     = DS_EVENT - DS_EVENT / 6,   // a rumble that has gone on for this long with a player that does not loop begins anew
};

// One reading of a controller.
typedef struct {
    uint64_t buttons;
    float    lt, rt, lx, ly, rx, ry;
} wm_ds_reading;

// What the title wants of the controller.
typedef struct {
    float low, high, lt, rt;        // rumble
    float resist_lt, resist_rt;
    float r, g, b;
    u64   says_lt, says_rt;         // op 4's words
} wm_ds_wishes;

@interface WinMacDSHapticChannel : NSObject
@property (nonatomic, strong) CHHapticEngine *engine;
@property (nonatomic, strong) id<CHHapticPatternPlayer> player;
@property (nonatomic, assign) BOOL loops;       // it goes on by itself (ds_plain)
@property (nonatomic, assign) uint64_t since_ms;        // when it began
@property (nonatomic, assign) float lastLevel;
@property (nonatomic, assign) BOOL started;
@property (nonatomic, assign) BOOL playing;
@property (nonatomic, assign) BOOL lost;        // the system's haptic server began anew: this player never plays again
@end

@implementation WinMacDSHapticChannel
@end

// A controller the system has named and that has not left. ds_queue's.
@interface WinMacDSPad : NSObject {
@public
    GCController *controller;
    BOOL          listed;       // the list has named it (it need not: some versions of macOS had an empty one)
    uint64_t      since_ms;     // when it was first named
    uint64_t      missing_ms;   // since when the list no longer names it; 0: it does
    uint64_t      came_ms;      // when its connect came while it was being read; 0: none did
    uint64_t      left_ms;      // when its disconnect came; 0: it is there
    uint64_t      used_ms;      // when it was last pressed or moved
    BOOL          beside;       // the one in use left, and nobody had used this one: it waits until somebody does
    wm_ds_reading last;
    uint64_t      known_ms;     // of another kind than a DualSense: when it was first read; 0: not yet
    wm_ds_reading from;         // the reading that last counted as used, at first where it rests
    BOOL          stale;        // `last` is from before it was let go: one that is gone says the same for good
    GCExtendedGamepad       *asked;             // the profile that was asked for Share and the paddles
    GCControllerButtonInput *extras[DS_EXTRAS]; // nil: it has none
    int                      more;              // ds_more, as Share has heard of it
    int                      turned;            // the stick that macOS has put on the D-pad: 0 none, 1 left, 2 right
    int                      thumb;             // DS_THUMB_*, for that one
    float                    own_x, own_y;      // where that stick itself said last that it is
    int                      own_moves;         // how often it has gone on from there as only a stick can
}
@end

@implementation WinMacDSPad
@end

// Rumble, triggers and light of one connection. Its queue is the only place that asks the system for them, and a request
// that never returns holds up that queue alone.
@interface WinMacDSOutputs : NSObject {
@public
    dispatch_queue_t       queue;
    GCController          *controller;
    WinMacDSHapticChannel *left;
    WinMacDSHapticChannel *right;
    BOOL                   ready;       // there are engines, and they have not refused
    BOOL                   split;
    uint64_t               made_ms;     // when they were last asked for
    int                    lt_mode;     // -1=unknown, 0=off, 1=vib, 2=resist, 3=op 4's word
    int                    rt_mode;
    float                  lt_val;
    float                  rt_val;
    u64                    lt_word;
    u64                    rt_word;
    int                    asked;       // how many effects the controller did not answer; DS_ASKS: the log has said what is
    BOOL                   asking;
    BOOL                   lit;         // the log has said that there is a light
    // Guarded by ds_lock.
    uint64_t               busy_ms;     // since when it passes a wish on; 0: it does not
    uint64_t               anew_ms;     // when a player that does not loop has to begin anew; 0: none plays
    BOOL                   closed;
    BOOL                   told;
}
@end

@implementation WinMacDSOutputs
@end

static os_unfair_lock ds_lock = OS_UNFAIR_LOCK_INIT;
static os_unfair_lock ds_life_lock = OS_UNFAIR_LOCK_INIT;
static _Atomic int    ds_inited_fast = 0;
static _Atomic int    ds_stopped = 0;
static _Atomic int    ds_app_active = 1;
static _Atomic int    ds_focus_asked = 0;
static _Atomic u64    ds_any_ms = 0;            // when any controller was last asked for (DS_POLL_ANY); 0: never
static _Atomic int    ds_every = 0;             // any controller will do, for good (DS_POLL_EVERY); neither: a DualSense alone
static _Atomic int    ds_more = 0;              // Share and the paddles do something (DS_POLL_MORE)
static _Atomic int    ds_plain = 0;             // the system refused a player that loops: the simple one from then on
static BOOL           ds_initialized = NO;

// The active pad, including the existing grace period for Bluetooth <-> USB.
// The presenter must never ask GameController or wait for the input queue.
static _Atomic int ds_guide_ps;
int wm_guide_dualsense(void)
{
    return atomic_load_explicit(&ds_guide_ps, memory_order_relaxed);
}

// Shared state guarded by ds_lock (Wine threads, ds_queue and the queue of the connection).
static uint64_t      ds_connected = 0;
static uint32_t      ds_kind = 0;               // what is read, or was at last
static wm_ds_reading ds_latest;
static uint32_t      ds_seq = 0;
static wm_ds_wishes  ds_wishes;
static uint64_t      ds_said_ms = 0;            // when op 4 last said something of the triggers
static BOOL          ds_motors_dirty = NO;
static BOOL          ds_light_set = NO;
static BOOL          ds_light_dirty = NO;

// State owned exclusively by ds_queue.
static dispatch_queue_t               ds_queue = nil;
static dispatch_queue_t               ds_list_queue = nil;
static dispatch_source_t              ds_timer = nil;
static uint64_t                       ds_timer_step = 0;    // nanoseconds between two ticks
static NSMutableArray<WinMacDSPad *> *ds_pads = nil;        // the newest last
static WinMacDSPad                   *ds_current = nil;     // the one that is read
static WinMacDSOutputs               *ds_outputs = nil;     // and its rumble, triggers and light
static BOOL                           ds_list_asked = NO;
static BOOL                           ds_rests = NO;        // the title gets it at rest (for the log)
static uint64_t                       ds_settle_ms = 0;     // look often until then
static uint64_t                       ds_look_ms = 0;       // the next look at the list
static uint64_t                       ds_focus_ms = 0;      // the next question about the focus
static uint64_t                       ds_gone_ms = 0;       // when the last one that was read left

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

// Milliseconds the Mac has been awake; never 0.
static inline uint64_t ds_clock_ms(void)
{
    return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / NSEC_PER_MSEC + 1;
}

static inline BOOL ds_is_stopped(void)
{
    return atomic_load_explicit(&ds_stopped, memory_order_acquire) != 0;
}

// ---- Rumble, triggers, light: on the queue of the connection ---------------------------------------------------------

static void ds_haptic_teardown(WinMacDSHapticChannel *ch)
{
    CHHapticEngine *closing_engine = ch.engine;
    id<CHHapticPatternPlayer> closing_player = ch.player;
    ch.engine = nil;
    ch.player = nil;
    ch.started = NO;
    ch.playing = NO;
    ch.lost = NO;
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

// An engine and its player. `loops`: one that goes on until it is stopped.
static BOOL ds_haptic_make(WinMacDSHapticChannel *ch, GCController *c, dispatch_queue_t queue,
                           GCHapticsLocality locality, float sharpness, BOOL loops)
{
    ds_haptic_teardown(ch);
    CHHapticEngine *engine = [c.haptics createEngineWithLocality:locality];
    if (!engine) return NO;
    engine.playsHapticsOnly = YES;
    engine.autoShutdownEnabled = NO;

    __weak WinMacDSHapticChannel *weak_ch = ch;
    __weak CHHapticEngine *weak_engine = engine;
    void (^stopped)(BOOL) = ^(BOOL lost) {
        dispatch_async(queue, ^{
            WinMacDSHapticChannel *strong_ch = weak_ch;
            CHHapticEngine *of = weak_engine;
            if (!of || strong_ch.engine != of) return;      // of one that was refused, or that has been replaced
            strong_ch.started = NO;
            strong_ch.playing = NO;
            if (lost) strong_ch.lost = YES;
        });
    };
    engine.resetHandler = ^{ stopped(YES); };
    engine.stoppedHandler = ^(CHHapticEngineStoppedReason reason) { (void)reason; stopped(NO); };

    CHHapticEventParameter *intensity = [[CHHapticEventParameter alloc]
        initWithParameterID:CHHapticEventParameterIDHapticIntensity value:1.0f];
    CHHapticEventParameter *sharp = [[CHHapticEventParameter alloc]
        initWithParameterID:CHHapticEventParameterIDHapticSharpness value:sharpness];
    CHHapticEvent *ev = [[CHHapticEvent alloc]
        initWithEventType:CHHapticEventTypeHapticContinuous
               parameters:@[intensity, sharp]
             relativeTime:0.0
                 duration:DS_EVENT / 1000.0];
    NSError *err = nil;
    CHHapticPattern *pat = [[CHHapticPattern alloc] initWithEvents:@[ev] parameters:@[] error:&err];
    if (!pat) return NO;
    id<CHHapticPatternPlayer> player;
    if (loops) {
        id<CHHapticAdvancedPatternPlayer> advanced = [engine createAdvancedPlayerWithPattern:pat error:&err];
        advanced.loopEnabled = YES;
        player = advanced;
    } else {
        player = [engine createPlayerWithPattern:pat error:&err];
    }
    if (!player) return NO;

    ch.engine = engine;
    ch.player = player;
    ch.loops = loops;
    return YES;
}

// macOS 27.2.1 gives no controller a player that loops: its controller service does not know the class the events come
// in (AVHapticEvent), throws the message away, and the engine is of no use after that. The simple player sends them another
// way, and that arrives. So it is asked for where the other one was refused, on an engine of its own.
static BOOL ds_haptic_setup(WinMacDSHapticChannel *ch, GCController *c, dispatch_queue_t queue,
                            GCHapticsLocality locality, float sharpness)
{
    if (!atomic_load(&ds_plain)) {
        if (ds_haptic_make(ch, c, queue, locality, sharpness, YES)) return YES;
        if (!ds_haptic_make(ch, c, queue, locality, sharpness, NO)) return NO;
        if (!atomic_exchange(&ds_plain, 1)) {
            fprintf(stderr, "winmac_metal: native controller rumble: this macOS refuses a player that loops, so a simple one plays\n");
        }
        return YES;
    }
    return ds_haptic_make(ch, c, queue, locality, sharpness, NO);
}

// NO when the engine or its player refuses.
static BOOL ds_haptic_apply(WinMacDSHapticChannel *ch, float level)
{
    if (!ch.engine) return YES;
    if (ch.lost) return NO;
    NSError *err = nil;
    if (level <= 0.005f) {
        if (ch.playing) {
            [ch.player stopAtTime:CHHapticTimeImmediate error:&err];
            ch.playing = NO;
            ch.lastLevel = 0.0f;
        }
        return YES;
    }

    if (!ch.started) {
        if (![ch.engine startAndReturnError:&err]) return NO;
        ch.started = YES;
        ch.playing = NO;
    }
    // A simple player ends with its event.
    if (ch.playing && !ch.loops && ds_clock_ms() >= ch.since_ms + DS_ANEW_MS) {
        [ch.player stopAtTime:CHHapticTimeImmediate error:&err];
        ch.playing = NO;
    }
    if (!ch.playing) {
        if (![ch.player startAtTime:CHHapticTimeImmediate error:&err]) {
            ch.started = NO;
            return NO;
        }
        ch.playing = YES;
        ch.since_ms = ds_clock_ms();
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
    return YES;
}

// Op 4's word for one trigger, as gameinput_triggers.rs (Effect::word) makes it:
//   bits 0-3    1: a stop that gives way, 4: resistance, 5: vibration
//   bits 4-15   of 1: in which tenth of the way it begins and in which it ends, from 0, and how strong (eighths)
//   bits 16-23  of 5: how fast (of 255)
//   bits 24-63  of 4 and 5: how strong in each tenth of the way (eighths), the first one lowest
enum { DS_DOES_POINT = 1, DS_DOES_PUSH = 4, DS_DOES_BUZZ = 5, DS_ZONES = GCDualSenseAdaptiveTriggerDiscretePositionCount };

static inline unsigned ds_four(u64 word, int at) { return (unsigned)(word >> at & 15); }

// The word without what does not belong to it, and 0 for one that says nothing or makes no sense.
static u64 ds_word(u64 word)
{
    const u64 zones = word >> 24 << 24, speed = word & 0xFF0000;
    switch (ds_four(word, 0)) {
    case DS_DOES_POINT: return ds_four(word, 4) < ds_four(word, 8) && ds_four(word, 8) < DS_ZONES && ds_four(word, 12) ? word & 0xFFFF : 0;
    case DS_DOES_PUSH:  return zones ? zones | DS_DOES_PUSH : 0;
    case DS_DOES_BUZZ:  return zones && speed ? zones | speed | DS_DOES_BUZZ : 0;
    default:            return 0;
    }
}

// The controller knows eight strengths, and macOS takes them as eighths. Of a stop's ends it takes ninths: with n / 9 the
// tenth of the way that is meant is the one that comes out, with n / 10 it would be the one before from the sixth on.
static void ds_word_apply(GCDualSenseAdaptiveTrigger *trig, u64 word)
{
    GCDualSenseAdaptiveTriggerPositionalResistiveStrengths push;
    GCDualSenseAdaptiveTriggerPositionalAmplitudes buzz;
    for (int i = 0; i < DS_ZONES; i++) push.values[i] = buzz.values[i] = (float)ds_four(word, 24 + 4 * i) / 8.0f;
    switch (ds_four(word, 0)) {
    case DS_DOES_POINT:
        [trig setModeWeaponWithStartPosition:(float)ds_four(word, 4) / (DS_ZONES - 1)
                                 endPosition:(float)ds_four(word, 8) / (DS_ZONES - 1)
                           resistiveStrength:(float)ds_four(word, 12) / 8.0f];
        break;
    case DS_DOES_PUSH:
        [trig setModeFeedbackWithResistiveStrengths:push];
        break;
    case DS_DOES_BUZZ:
        [trig setModeVibrationWithAmplitudes:buzz frequency:(float)(word >> 16 & 0xFF) / 255.0f];
        break;
    }
}

// The title's buzz goes first, then what op 4 says, then the resistance that is always there.
static void ds_trigger_apply(GCDualSenseAdaptiveTrigger *trig, float vib, u64 word, float resist,
                             int *last_mode, float *last_val, u64 *last_word)
{
    if (!trig) return;
    if (vib > 0.01f) {
        if (*last_mode != 1 || fabsf(vib - *last_val) > 0.015f) {
            [trig setModeVibrationWithStartPosition:0.05f amplitude:vib frequency:0.35f];
            *last_mode = 1;
            *last_val = vib;
        }
    } else if (word) {
        if (*last_mode != 3 || word != *last_word) {
            ds_word_apply(trig, word);
            *last_mode = 3;
            *last_word = word;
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

static GCDualSenseGamepad *ds_own_profile(GCController *c)
{
    GCExtendedGamepad *gp = c.extendedGamepad;
    return [gp isKindOfClass:[GCDualSenseGamepad class]] ? (GCDualSenseGamepad *)gp : nil;
}

// Gets the engines, and new ones after a refusal.
static void ds_haptics_make(WinMacDSOutputs *o)
{
    GCController *c = o->controller;
    uint64_t now = ds_clock_ms();
    if (o->ready || !c.haptics || (o->made_ms && now < o->made_ms + DS_REMAKE_MS)) return;
    NSSet<GCHapticsLocality> *locs = c.haptics.supportedLocalities;
    o->split = NO;
    if ([locs containsObject:GCHapticsLocalityLeftHandle] && [locs containsObject:GCHapticsLocalityRightHandle]) {
        BOOL ok_l = ds_haptic_setup(o->left, c, o->queue, GCHapticsLocalityLeftHandle, 0.15f);
        BOOL ok_r = ds_haptic_setup(o->right, c, o->queue, GCHapticsLocalityRightHandle, 0.85f);
        o->split = ok_l && ok_r;
        if (!o->split) {
            ds_haptic_teardown(o->left);
            ds_haptic_teardown(o->right);
        }
    }
    o->ready = o->split;
    if (!o->split) {
        GCHapticsLocality loc = [locs containsObject:GCHapticsLocalityHandles] ? GCHapticsLocalityHandles
                                                                               : GCHapticsLocalityDefault;
        o->ready = ds_haptic_setup(o->left, c, o->queue, loc, 0.45f);
    }
    if (!o->made_ms) {
        fprintf(stderr, "winmac_metal: native controller rumble %s after %llu ms (split_haptics=%d)\n",
                o->ready ? "ready" : "refused by the system", ds_clock_ms() - now, (int)o->split);
    }
    o->made_ms = now;
}

static void ds_haptics_apply(WinMacDSOutputs *o, const wm_ds_wishes *w)
{
    ds_haptics_make(o);
    BOOL left = ds_haptic_apply(o->left, o->split ? w->low : fmaxf(w->low, w->high));
    BOOL right = ds_haptic_apply(o->right, o->split ? w->high : 0.0f);
    if (!left || !right) o->ready = NO;
    uint64_t anew = 0;
    for (WinMacDSHapticChannel *ch in @[o->left, o->right]) {
        if (ch.playing && !ch.loops && (!anew || ch.since_ms + DS_ANEW_MS < anew)) anew = ch.since_ms + DS_ANEW_MS;
    }
    os_unfair_lock_lock(&ds_lock);
    o->anew_ms = anew;
    os_unfair_lock_unlock(&ds_lock);
}

static void ds_triggers_apply(WinMacDSOutputs *o, const wm_ds_wishes *w)
{
    GCDualSenseGamepad *gp = ds_own_profile(o->controller);
    ds_trigger_apply(gp.leftTrigger, w->lt, w->says_lt, w->resist_lt, &o->lt_mode, &o->lt_val, &o->lt_word);
    ds_trigger_apply(gp.rightTrigger, w->rt, w->says_rt, w->resist_rt, &o->rt_mode, &o->rt_val, &o->rt_word);
}

// An exception out of the frameworks costs the request, not the process.
static void ds_try(dispatch_block_t request)
{
    @try {
        request();
    } @catch (NSException *e) {
        static _Atomic int told = 0;
        if (atomic_fetch_add(&told, 1) < 3) {
            fprintf(stderr, "winmac_metal: native controller: rumble or light refused: %s\n", e.reason.UTF8String ?: "?");
        }
    }
}

// Whether the controller does what its triggers are told: it says itself what they are at. The log says it once. A player
// on a beta of macOS felt nothing in them, and his log could not tell whether there was nothing to feel or macOS did not
// pass it on.
static void ds_triggers_ask(WinMacDSOutputs *o)
{
    const BOOL lt = o->lt_mode > 0, rt = o->rt_mode > 0;
    if (o->asked >= DS_ASKS || o->asking || (!lt && !rt)) return;
    o->asking = YES;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, DS_ANSWER_MS * (int64_t)NSEC_PER_MSEC), o->queue, ^{
        o->asking = NO;
        if (lt != (o->lt_mode > 0) || rt != (o->rt_mode > 0)) return;       // it was over sooner: the next one will do
        ds_try(^{
            GCDualSenseGamepad *gp = ds_own_profile(o->controller);
            if (!gp) return;
            const BOOL does = (!lt || gp.leftTrigger.mode != GCDualSenseAdaptiveTriggerModeOff) &&
                              (!rt || gp.rightTrigger.mode != GCDualSenseAdaptiveTriggerModeOff);
            if (!does && ++o->asked < DS_ASKS) return;
            o->asked = DS_ASKS;
            fprintf(stderr, "winmac_metal: native controller triggers: %s\n",
                    does ? "the controller does what they are told" : "told three times, and the controller did not do it: macOS does not pass it on");
        });
    });
}

// Passes the newest wishes on until there is none left.
static void ds_outputs_run(WinMacDSOutputs *o)
{
    for (;;) {
        os_unfair_lock_lock(&ds_lock);
        // Read under the lock: ds_set_active asks for the motors under it, after it has changed this.
        BOOL active = atomic_load_explicit(&ds_app_active, memory_order_acquire) != 0;
        wm_ds_wishes w = ds_wishes;
        BOOL motors = ds_motors_dirty && !o->closed, light = ds_light_dirty && !o->closed;
        if (motors) ds_motors_dirty = NO;
        if (light) ds_light_dirty = NO;
        o->busy_ms = motors || light ? ds_clock_ms() : 0;
        os_unfair_lock_unlock(&ds_lock);
        if (!motors && !light) return;
        if (!active) {
            w.low = w.high = w.lt = w.rt = w.resist_lt = w.resist_rt = 0.0f;
            w.says_lt = w.says_rt = 0;
        }
        @autoreleasepool {
            // The rumble last: of the three it is the one that has been seen to fail.
            if (light) ds_try(^{
                GCDeviceLight *lamp = o->controller.light;
                lamp.color = [[GCColor alloc] initWithRed:w.r green:w.g blue:w.b];
                if (o->lit) return;
                o->lit = YES;
                if (lamp) fprintf(stderr, "winmac_metal: native controller light: red %.2f, green %.2f, blue %.2f\n", w.r, w.g, w.b);
                else fprintf(stderr, "winmac_metal: native controller light: macOS has none for this one\n");
            });
            if (motors) ds_try(^{ ds_triggers_apply(o, &w); });
            if (motors) ds_triggers_ask(o);
            if (motors) ds_try(^{ ds_haptics_apply(o, &w); });
        }
    }
}

static WinMacDSOutputs *ds_outputs_open(GCController *c)
{
    WinMacDSOutputs *o = [WinMacDSOutputs new];
    o->queue = dispatch_queue_create("winmac.dualsense.outputs", dispatch_queue_attr_make_with_qos_class(
        DISPATCH_QUEUE_SERIAL, QOS_CLASS_USER_INITIATED, 0));
    o->controller = c;
    o->left = [WinMacDSHapticChannel new];
    o->right = [WinMacDSHapticChannel new];
    o->lt_mode = o->rt_mode = -1;
    o->lt_val = o->rt_val = -1.0f;
    return o;
}

// Has the connection's queue pass on what is wanted, unless it is at it.
static void ds_outputs_ask(WinMacDSOutputs *o, uint64_t now)
{
    os_unfair_lock_lock(&ds_lock);
    if (o->anew_ms && now >= o->anew_ms) {
        ds_motors_dirty = YES;
        o->anew_ms = 0;
    }
    BOOL start = (ds_motors_dirty || ds_light_dirty) && !o->busy_ms;
    BOOL hung = o->busy_ms && now > o->busy_ms + DS_HUNG_MS && !o->told;
    if (start) o->busy_ms = now;
    if (hung) o->told = YES;
    os_unfair_lock_unlock(&ds_lock);
    if (start) dispatch_async(o->queue, ^{ ds_outputs_run(o); });
    if (hung) {
        fprintf(stderr, "winmac_metal: native controller: the system has not answered about rumble or light for 2 seconds; "
                        "the input goes on without them\n");
    }
}

// The end of a connection; `there`: its controller still is, so its triggers have to be let go. The time in the log is
// how long the system took: without the line it never answered.
static void ds_outputs_close(WinMacDSOutputs *o, BOOL there, dispatch_block_t done)
{
    uint64_t from = ds_clock_ms();
    os_unfair_lock_lock(&ds_lock);
    o->closed = YES;
    os_unfair_lock_unlock(&ds_lock);
    dispatch_async(o->queue, ^{
        @autoreleasepool {
            if (there) ds_try(^{ ds_triggers_apply(o, &(wm_ds_wishes){0}); });
            ds_try(^{ ds_haptic_teardown(o->left); });
            ds_try(^{ ds_haptic_teardown(o->right); });
            o->controller = nil;
        }
        fprintf(stderr, "winmac_metal: native controller rumble ended after %llu ms\n", ds_clock_ms() - from);
        if (done) done();
    });
}

// Under ds_lock: the triggers do what op 4 says from now on.
static void ds_say(u64 left, u64 right)
{
    if (ds_wishes.says_lt == left && ds_wishes.says_rt == right) return;
    ds_wishes.says_lt = left;
    ds_wishes.says_rt = right;
    ds_motors_dirty = YES;
}

// ---- Focus -----------------------------------------------------------------------------------------------------------

static void ds_set_active(BOOL active)
{
    if (atomic_exchange_explicit(&ds_app_active, active, memory_order_acq_rel) == active) return;
    // The rumble stops, or goes on, with the next tick.
    os_unfair_lock_lock(&ds_lock);
    ds_motors_dirty = YES;
    os_unfair_lock_unlock(&ds_lock);
}

// Asks AppKit on the main queue; never waits for it, and never has two questions there.
static void ds_ask_focus(void)
{
    if (atomic_exchange_explicit(&ds_focus_asked, 1, memory_order_acq_rel)) return;
    dispatch_async(dispatch_get_main_queue(), ^{
        atomic_store_explicit(&ds_focus_asked, 0, memory_order_release);
        ds_set_active(!NSApp || NSApp.isActive);
    });
}

// ---- Which controller: on ds_queue -----------------------------------------------------------------------------------

// A controller the system calls a DualSense is one also as long as it has no DualSense profile.
static BOOL ds_is_dualsense(GCController *c)
{
    return ds_own_profile(c) || [c.productCategory hasPrefix:GCProductCategoryDualSense];
}

// What it is, by the name the system has for it, and by its profile where the name is a new one. The window asks the same
// (tools/starter/app/PadHub.swift): the settings are for a kind.
static uint32_t ds_kind_of(GCController *c)
{
    if (ds_is_dualsense(c)) return DS_KIND_DUALSENSE;
    NSString *name = c.productCategory.lowercaseString ?: @"";
    GCExtendedGamepad *gp = c.extendedGamepad;
    if ([gp isKindOfClass:[GCDualShockGamepad class]] || [name hasPrefix:@"dualshock"]) return DS_KIND_DUALSHOCK4;
    if ([gp isKindOfClass:[GCXboxGamepad class]] || [name hasPrefix:@"xbox"]) return DS_KIND_XBOX;
    for (NSString *part in @[@"nintendo", @"switch", @"joy-con", @"joycon"]) {
        if ([name containsString:part]) return DS_KIND_NINTENDO;
    }
    return DS_KIND_OTHER;
}

// The profile to read; nil while there is none, or while a DualSense alone will do and this is another controller.
static GCExtendedGamepad *ds_profile(GCController *c)
{
    GCExtendedGamepad *gp = c.extendedGamepad;
    BOOL any = atomic_load_explicit(&ds_every, memory_order_relaxed) || atomic_load_explicit(&ds_any_ms, memory_order_relaxed);
    return gp && (any || ds_is_dualsense(c)) ? gp : nil;
}

// The touchpad's click; nil where there is no touchpad.
static GCControllerButtonInput *ds_touchpad(GCExtendedGamepad *gp)
{
    if ([gp isKindOfClass:[GCDualSenseGamepad class]]) return ((GCDualSenseGamepad *)gp).touchpadButton;
    if ([gp isKindOfClass:[GCDualShockGamepad class]]) return ((GCDualShockGamepad *)gp).touchpadButton;
    return nil;
}

// System Settings, Game Controllers: a stick can act as the D-pad there, for every game at once. Nobody can walk here then,
// and nothing says why. So a stick stays a stick (WINMAC_PAD_STICKS=0: it is what macOS makes of it). Mostly the D-pad is
// still the D-pad as well, and of the two the larger value comes. It gives all or nothing and a stick everything in
// between, and the same thumb has both: what it has begun with counts until it lets go. The view that GameController has
// of a controller without those settings (unmappedInput) shows the same as the usual one (macOS 27.2.1).
enum { DS_THUMB_OFF, DS_THUMB_STICK, DS_THUMB_DPAD };
static int ds_thumb(int before, const float v[4])
{
    BOOL off = YES, whole = YES;
    for (int i = 0; i < 4; i++) {
        if (v[i] < 0.1f) continue;          // a stick at rest trembles
        off = NO;
        if (v[i] < 1.0f) whole = NO;
    }
    if (off) return DS_THUMB_OFF;
    if (!whole) return DS_THUMB_STICK;
    return before == DS_THUMB_OFF ? DS_THUMB_DPAD : before;    // from rest to the end in one go
}

static void ds_directions(GCControllerDirectionPad *d, float v[4])
{
    v[0] = d.up.value; v[1] = d.down.value; v[2] = d.left.value; v[3] = d.right.value;
}

// A D-pad on a stick gives 0, 1 or a corner of the circle, and never this.
static BOOL ds_between(float v)
{
    v = fabsf(v);
    return v > 0.1f && v < 0.99f && fabsf(v - 0.7071f) > 0.01f;
}

enum { DS_OWN_MOVES = 4 };
static void ds_sticks_stay(WinMacDSPad *p, GCExtendedGamepad *gp, wm_ds_reading *r)
{
    static int as_macos = -1;
    if (as_macos < 0) {
        const char *said = getenv("WINMAC_PAD_STICKS");
        as_macos = said && !strcmp(said, "0");
    }
    BOOL (^lands)(NSString *, NSString *) = ^BOOL(NSString *what, NSString *where) {
        return [[gp mappedElementAliasForPhysicalInputName:what] isEqualToString:where];
    };
    const BOOL left = lands(GCInputLeftThumbstick, GCInputDirectionPad);
    const int turned = as_macos ? 0 : left ? 1 : lands(GCInputRightThumbstick, GCInputDirectionPad) ? 2 : 0;
    NSString *own = left ? GCInputLeftThumbstick : GCInputRightThumbstick;
    float *x = left ? &r->lx : &r->rx, *y = left ? &r->ly : &r->ry;
    if (turned != p->turned) {
        p->turned = turned;
        p->own_x = *x; p->own_y = *y;
        p->own_moves = 0;
        if (turned) {
            fprintf(stderr, "winmac_metal: native controller: macOS makes its %s stick the D-pad (System Settings, Game "
                    "Controllers); it stays a stick here\n", left ? "left" : "right");
        }
    }
    if (!turned) return;

    // The stick itself says nothing new then: it stands where it was last, or the D-pad is on it. If it goes on like a
    // stick, macOS says that of it and does not do it, and everything is where it belongs. Never seen so far.
    if (p->own_moves < DS_OWN_MOVES && (*x != p->own_x || *y != p->own_y) &&
        !lands(left ? GCInputRightThumbstick : GCInputLeftThumbstick, own)) {
        p->own_x = *x; p->own_y = *y;
        if ((ds_between(*x) || ds_between(*y)) && ++p->own_moves == DS_OWN_MOVES) {
            fprintf(stderr, "winmac_metal: native controller: that stick still moves by itself; it stays as it comes\n");
        }
    }
    if (p->own_moves == DS_OWN_MOVES) return;

    float stick[4], dpad[4] = {0};
    ds_directions(gp.dpad, stick);
    if (lands(GCInputDirectionPad, GCInputDirectionPad)) {
        p->thumb = ds_thumb(p->thumb, stick);
        if (p->thumb == DS_THUMB_DPAD) {
            memcpy(dpad, stick, sizeof dpad);
            memset(stick, 0, sizeof stick);
        }
    } else if (lands(GCInputDirectionPad, own)) {
        ds_directions(left ? gp.leftThumbstick : gp.rightThumbstick, dpad);     // the two have changed places
    }
    r->buttons &= ~(uint64_t)DS_BTN_DPAD;
    for (int i = 0; i < 4; i++) {
        if (dpad[i] > 0.5f) r->buttons |= (uint64_t)DS_BTN_UP << i;
    }
    *x = ds_clamp_axis(stick[3] - stick[2]);
    *y = ds_clamp_axis(stick[0] - stick[1]);
}

// A, B, X and Y go by their place (GCExtendedGamepad.h): on a DualShock 4 they are cross, circle, square and triangle,
// Menu and View are Options and Share. What a controller lacks is nil and never pressed.
static wm_ds_reading ds_read(WinMacDSPad *p, GCExtendedGamepad *gp)
{
    // Asked for by name, as every profile knows that question; what it has stays the same, so it is asked once.
    if (p->asked != gp) {
        p->asked = gp;
        NSDictionary<NSString *, GCControllerButtonInput *> *all = gp.buttons;
        NSString *names[DS_EXTRAS] = { GCInputButtonShare, GCInputXboxPaddleOne, GCInputXboxPaddleTwo, GCInputXboxPaddleThree,
                                       GCInputXboxPaddleFour };
        for (int i = 0; i < DS_EXTRAS; i++) p->extras[i] = all[names[i]];
    }
    uint64_t btns = 0;
    if (gp.buttonMenu.pressed)                                  btns |= DS_BTN_MENU;
    if (gp.buttonOptions.pressed)                               btns |= DS_BTN_VIEW | DS_MORE_CREATE;
    if (ds_touchpad(gp).pressed)                                btns |= DS_BTN_VIEW | DS_MORE_TOUCHPAD;
    for (int i = 0; i < DS_EXTRAS; i++) {
        if (p->extras[i].pressed)                               btns |= DS_MORE_SHARE << i;
    }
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
    wm_ds_reading r = {
        .buttons = btns,
        .lt = ds_clamp01(gp.leftTrigger.value),
        .rt = ds_clamp01(gp.rightTrigger.value),
        .lx = ds_clamp_axis(gp.leftThumbstick.xAxis.value),
        .ly = ds_clamp_axis(gp.leftThumbstick.yAxis.value),
        .rx = ds_clamp_axis(gp.rightThumbstick.xAxis.value),
        .ry = ds_clamp_axis(gp.rightThumbstick.yAxis.value),
    };
    if (gp.hasRemappedElements) ds_sticks_stay(p, gp, &r);
    else p->turned = 0;
    return r;
}

static BOOL ds_moved(const wm_ds_reading *a, const wm_ds_reading *b)
{
    return fabsf(a->lt - b->lt) > 0.4f || fabsf(a->rt - b->rt) > 0.4f || fabsf(a->lx - b->lx) > 0.4f ||
           fabsf(a->ly - b->ly) > 0.4f || fabsf(a->rx - b->rx) > 0.4f || fabsf(a->ry - b->ry) > 0.4f;
}

// A gamepad the system has a name for (DualShock 4, Xbox and so on): its sticks and triggers go back to zero by themselves.
// Of what it only calls a HID device nobody knows that: a throttle stays where it was left, and may tremble there for good.
static BOOL ds_springs_back(GCController *c)
{
    NSString *kind = c.productCategory;
    return kind && ![kind isEqualToString:GCProductCategoryHID];
}

// Used is what changes and is well off rest: the noise of a stick at rest is not, nor is the last reading of a
// controller that went with a button down. Of another kind than a DualSense nobody knows where it rests (a throttle, a
// pedal, a switch that is on): there it is a button that goes down, or an axis that goes a good way. The very first
// reading may be from before the controller has said anything: in the first DS_REST_MS an axis that jumps only says where
// that way begins. That goes for what macOS only calls a HID device. A gamepad rests at zero, so what jumps there is
// held, by somebody whose controller was away for a moment. A gamepad that somebody has used counts like a DualSense from
// then on: who holds the stick and the trigger does not lose the game to a knock at the controller beside.
// Share and the paddles count only where they do something.
static void ds_note(WinMacDSPad *p, const wm_ds_reading *seen, uint64_t now)
{
    static const wm_ds_reading zero;
    wm_ds_reading counts = *seen;
    const wm_ds_reading *r = &counts;
    const BOOL more = atomic_load_explicit(&ds_more, memory_order_relaxed);
    counts.buttons &= more ? ~(DS_MORE_CREATE | DS_MORE_TOUCHPAD) : DS_MORE_CREATE - 1;
    BOOL other = !ds_is_dualsense(p->controller);
    if (other && !p->known_ms) {
        p->known_ms = now;
        p->last = p->from = *r;
        return;
    }
    if (memcmp(&p->last, r, sizeof *r) == 0) return;
    uint64_t pressed = r->buttons & ~p->last.buttons;
    p->last = *r;
    p->stale = NO;
    BOOL used;
    if (other) {
        if (now < p->known_ms + DS_REST_MS && ds_moved(r, &p->from) && !ds_springs_back(p->controller)) p->from = *r;
        BOOL held = p->used_ms && (r->buttons || ds_moved(r, &zero)) && ds_springs_back(p->controller);
        used = pressed || held || ds_moved(r, &p->from);
    } else {
        used = r->buttons || r->lt > 0.2f || r->rt > 0.2f || fabsf(r->lx) > 0.4f || fabsf(r->ly) > 0.4f ||
               fabsf(r->rx) > 0.4f || fabsf(r->ry) > 0.4f;
    }
    if (used) {
        p->used_ms = now;
        p->from = *r;
    }
}

// Another kind than a DualSense that nobody has used yet: a DualSense goes before it, and the title gets it at rest.
static BOOL ds_unused(WinMacDSPad *p)
{
    return !p->used_ms && !ds_is_dualsense(p->controller);
}

// It lay there unused when the one in use left: not the title's before somebody uses it.
static BOOL ds_waits(WinMacDSPad *p)
{
    return p->beside && !p->used_ms && !p->left_ms;
}

// None is read, and one waits.
static BOOL ds_waiting(void)
{
    if (ds_current) return NO;
    for (WinMacDSPad *p in ds_pads) {
        if (ds_waits(p)) return YES;
    }
    return NO;
}

static WinMacDSPad *ds_find(GCController *c)
{
    for (WinMacDSPad *p in ds_pads) {
        if (p->controller == c) return p;
    }
    return nil;
}

static WinMacDSPad *ds_add(GCController *c)
{
    WinMacDSPad *p = [WinMacDSPad new];
    p->controller = c;
    p->since_ms = ds_clock_ms();
    [ds_pads addObject:p];
    if (!ds_profile(c)) {
        fprintf(stderr, "winmac_metal: native controller: the system names one that is not read, or not yet (%s)\n",
                c.productCategory.UTF8String ?: "?");
    }
    return p;
}

// The timer reads the controller 120 times a second, also one that waits; without one it only looks whether there is one.
static void ds_set_timer(uint64_t now)
{
    BOOL reads = ds_current || ds_waiting();
    uint64_t step = reads              ? NSEC_PER_SEC / 120
                  : now < ds_settle_ms ? DS_LOOK_FAST * NSEC_PER_MSEC
                                       : DS_LOOK_MS * NSEC_PER_MSEC;
    if (step == ds_timer_step) return;
    ds_timer_step = step;
    dispatch_source_set_timer(ds_timer, dispatch_time(DISPATCH_TIME_NOW, reads ? 0 : (int64_t)step), step,
                              reads ? NSEC_PER_MSEC : step / 5);
}

// The one that is read has left. If somebody had used it, and nobody any of the others, these wait. One that came only
// just before does not: that is the same controller again, by its cable.
static void ds_others_wait(uint64_t now)
{
    if (!atomic_load_explicit(&ds_every, memory_order_relaxed) || !ds_current->used_ms) return;
    for (WinMacDSPad *p in ds_pads) {
        if (p != ds_current && p->used_ms && !p->left_ms && !p->missing_ms) return;
    }
    for (WinMacDSPad *p in ds_pads) {
        if (p == ds_current || p->beside || now < p->since_ms + DS_SETTLE_MS || !ds_profile(p->controller)) continue;
        p->beside = YES;
        fprintf(stderr, "winmac_metal: native controller: another one is there (%s); it is read once somebody uses it\n",
                p->controller.productCategory.UTF8String ?: "?");
    }
}

// The title first, the system after: at rest at once, and gone when none is back within DS_GRACE_MS (ds_tick). `there`:
// the controller still is.
static void ds_detach(const char *why, BOOL there)
{
    WinMacDSOutputs *o = ds_outputs;
    ds_gone_ms = ds_clock_ms();
    if (!there) ds_others_wait(ds_gone_ms);
    ds_current->stale = YES;
    ds_current = nil;
    ds_outputs = nil;
    os_unfair_lock_lock(&ds_lock);
    memset(&ds_latest, 0, sizeof ds_latest);
    ds_seq++;
    os_unfair_lock_unlock(&ds_lock);
    fprintf(stderr, "winmac_metal: native controller no longer read (%s)\n", why);
    ds_outputs_close(o, there, nil);
}

// Also while it is read: a DualSense may be named as what it is only later.
static void ds_name(void)
{
    if (!ds_current) return;
    const uint32_t kind = ds_kind_of(ds_current->controller);
    os_unfair_lock_lock(&ds_lock);
    ds_kind = kind;
    os_unfair_lock_unlock(&ds_lock);
}

static void ds_attach(WinMacDSPad *p)
{
    GCController *c = p->controller;
    const BOOL is_ps = ds_is_dualsense(c);
    ds_current = p;
    ds_outputs = ds_outputs_open(c);
    ds_rests = NO;
    ds_name();
    c.handlerQueue = ds_queue;
    // The framework keeps input from an app it takes for one in the background; whether the title gets it is decided
    // here alone (ds_app_active).
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{ GCController.shouldMonitorBackgroundEvents = YES; });

    os_unfair_lock_lock(&ds_lock);
    ds_connected = 1;
    atomic_store_explicit(&ds_guide_ps, is_ps, memory_order_relaxed);
    ds_light_dirty = ds_light_set;
    ds_say(0, 0);       // that was about the one before
    ds_motors_dirty = YES;
    ds_seq++;
    os_unfair_lock_unlock(&ds_lock);

    if (is_ps) {
        fprintf(stderr, "winmac_metal: native DualSense connected (%s%s)\n", c.vendorName.UTF8String ?: "DualSense",
                ds_own_profile(c) ? "" : ", through its general profile");
    } else {
        fprintf(stderr, "winmac_metal: native controller connected (%s, %s)\n", c.vendorName.UTF8String ?: "?",
                c.productCategory.UTF8String ?: "?");
    }
    ds_ask_focus();
}

// Any controller will do only for somebody whose own way has none for a while (gameinput_controller.rs, Rescue).
static BOOL ds_idle(uint64_t now)
{
    uint64_t asked = atomic_load_explicit(&ds_any_ms, memory_order_relaxed);
    return asked && now > asked + DS_IDLE_MS;
}

// Takes the newest one that can be read when none is, a DualSense before the others, and none that waits.
static void ds_choose(uint64_t now)
{
    WinMacDSPad *best = nil;
    for (WinMacDSPad *p in ds_pads.reverseObjectEnumerator) {
        if (ds_current || ds_idle(now)) break;
        if (p->left_ms || ds_waits(p) || !ds_profile(p->controller)) continue;
        if (!best || (ds_is_dualsense(p->controller) && !ds_is_dualsense(best->controller))) best = p;
    }
    if (best) ds_attach(best);
    ds_set_timer(now);
}

static void ds_look_often(uint64_t now)
{
    ds_settle_ms = now + DS_SETTLE_MS;
    if (ds_look_ms > now + DS_LOOK_FAST) ds_look_ms = now + DS_LOOK_FAST;
}

static void ds_listed(NSArray<GCController *> *list)
{
    uint64_t now = ds_clock_ms();
    for (GCController *c in list) {
        WinMacDSPad *p = ds_find(c) ?: ds_add(c);
        p->listed = YES;
        p->missing_ms = 0;
        if (p->left_ms && now >= p->left_ms + DS_LEFT_MS) p->left_ms = 0;
    }
    for (NSUInteger i = ds_pads.count; i-- > 0;) {
        WinMacDSPad *p = ds_pads[i];
        if ([list indexOfObjectIdenticalTo:p->controller] != NSNotFound) continue;
        if (!p->left_ms) {
            if (!p->listed) continue;       // the list has never named it: its notifications count alone
            if (!p->missing_ms) {
                p->missing_ms = now;
                ds_look_often(now);
            }
            if (now < p->missing_ms + DS_MISSING_MS) continue;
        }
        [ds_pads removeObjectAtIndex:i];
        if (p == ds_current) ds_detach("the system no longer lists it", NO);
    }
    ds_choose(now);
    ds_name();
}

static void ds_ask_list(void)
{
    if (ds_list_asked) return;
    ds_list_asked = YES;
    dispatch_async(ds_list_queue, ^{
        @autoreleasepool {
            NSArray<GCController *> *list = [GCController controllers];
            dispatch_async(ds_queue, ^{
                @autoreleasepool {
                    ds_list_asked = NO;
                    if (!ds_is_stopped()) ds_listed(list);
                }
            });
        }
    });
}

static void ds_came(GCController *c, uint64_t now)
{
    WinMacDSPad *p = ds_find(c);
    if (p && p == ds_current) {
        p->came_ms = now;                               // its disconnect may still be on the way
    } else {
        if (p) [ds_pads removeObjectIdenticalTo:p];     // it has been away and starts anew
        ds_add(c);
    }
}

static void ds_went(GCController *c, uint64_t now)
{
    WinMacDSPad *p = ds_find(c);
    if (!p) return;
    // After its own connect this one is about the time before: the controller is there, only its rumble is an old one's.
    BOOL late = p->came_ms && now < p->came_ms + DS_SETTLE_MS;
    p->came_ms = 0;
    p->left_ms = late ? 0 : now;
    if (p == ds_current) ds_detach("disconnected", NO);
}

// Another one is there as well: the one that is used is read, and before that a DualSense, unless it waits. YES when that
// is another than before.
static BOOL ds_follow(uint64_t now)
{
    for (WinMacDSPad *p in ds_pads) {
        GCExtendedGamepad *gp = p == ds_current ? nil : ds_profile(p->controller);
        if (!gp) continue;
        wm_ds_reading r = ds_read(p, gp);
        ds_note(p, &r, now);
        BOOL used = p->used_ms == now && now >= ds_current->used_ms + DS_SWITCH_MS;
        BOOL first = ds_unused(ds_current) && !p->left_ms && !p->stale && !ds_waits(p) && ds_is_dualsense(p->controller);
        if (used || first) {
            p->left_ms = 0;
            ds_detach(used ? "another one is used" : "a DualSense goes first", YES);
            ds_attach(p);
            return YES;
        }
    }
    return NO;
}

static void ds_tick(void)
{
    if (ds_is_stopped()) return;
    uint64_t now = ds_clock_ms();
    if (ds_current && ds_idle(now)) ds_detach("nobody asks for it", YES);
    if (now >= ds_look_ms || (!ds_current && !ds_waiting())) {
        ds_look_ms = now + (now < ds_settle_ms ? DS_LOOK_FAST : DS_LOOK_MS);
        ds_ask_list();
    }
    if (!ds_current) {
        os_unfair_lock_lock(&ds_lock);
        if (ds_connected && now >= ds_gone_ms + DS_GRACE_MS) {
            ds_connected = 0;
            atomic_store_explicit(&ds_guide_ps, 0, memory_order_relaxed);
            ds_wishes.low = ds_wishes.high = ds_wishes.lt = ds_wishes.rt = 0.0f;
            ds_motors_dirty = NO;
            ds_seq++;
        }
        os_unfair_lock_unlock(&ds_lock);
        for (WinMacDSPad *p in ds_pads) {
            GCExtendedGamepad *gp = ds_waits(p) ? ds_profile(p->controller) : nil;
            if (!gp) continue;
            wm_ds_reading r = ds_read(p, gp);
            ds_note(p, &r, now);
        }
        ds_choose(now);     // one that can be read, or is used, only now
        return;
    }

    // Without a profile for a moment it is at rest; whether it is gone is for the list to say.
    GCExtendedGamepad *gp = ds_profile(ds_current->controller);
    wm_ds_reading r = {0};
    if (gp) {
        r = ds_read(ds_current, gp);
        ds_note(ds_current, &r, now);
    }
    if (ds_pads.count > 1 && ds_follow(now)) return;

    // macOS takes a picture of the screen with Share. Not while it does something here.
    const int more = atomic_load_explicit(&ds_more, memory_order_relaxed);
    if (gp && ds_current->more != more) {
        ds_current->more = more;
        GCControllerButtonInput *share = ds_current->extras[0];
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
            ds_try(^{ share.preferredSystemGestureState = more ? GCSystemGestureStateDisabled : GCSystemGestureStateEnabled; });
        });
    }

    BOOL active = atomic_load_explicit(&ds_app_active, memory_order_acquire) != 0;
    if (!active || ds_current->stale || ds_unused(ds_current)) memset(&r, 0, sizeof r);
    if (!active && now >= ds_focus_ms) {
        ds_focus_ms = now + DS_FOCUS_MS;
        ds_ask_focus();
    }
    if (ds_rests == active) {
        ds_rests = !active;
        fprintf(stderr, "winmac_metal: native controller %s\n",
                active ? "read again: the title is in front" : "at rest: the title is not in front");
    }

    os_unfair_lock_lock(&ds_lock);
    ds_latest = r;
    if (now > ds_said_ms + DS_SAID_MS) ds_say(0, 0);
    ds_seq++;
    os_unfair_lock_unlock(&ds_lock);
    ds_outputs_ask(ds_outputs, now);
}

// ---- Start and end ---------------------------------------------------------------------------------------------------

static void ds_notified(NSNotification *note, void (*what)(GCController *, uint64_t))
{
    GCController *c = [note.object isKindOfClass:[GCController class]] ? note.object : nil;
    dispatch_async(ds_queue, ^{
        @autoreleasepool {
            if (ds_is_stopped()) return;
            uint64_t now = ds_clock_ms();
            if (c) what(c, now);
            ds_look_often(now);
            ds_choose(now);
            ds_ask_list();
        }
    });
}

static BOOL ds_ensure_init(void)
{
    if (atomic_load_explicit(&ds_inited_fast, memory_order_acquire)) return !ds_is_stopped();
    os_unfair_lock_lock(&ds_life_lock);
    if (ds_is_stopped()) {
        os_unfair_lock_unlock(&ds_life_lock);
        return NO;
    }
    if (!ds_initialized) {
        dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_qos_class(
            DISPATCH_QUEUE_SERIAL, QOS_CLASS_USER_INITIATED, 0);
        ds_queue = dispatch_queue_create("winmac.dualsense", attr);
        ds_list_queue = dispatch_queue_create("winmac.dualsense.list", attr);
        ds_pads = [NSMutableArray array];
        ds_timer = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, ds_queue);
        dispatch_source_set_event_handler(ds_timer, ^{
            @autoreleasepool { ds_tick(); }
        });

        // The observers stay after a shutdown; what they say then goes nowhere (ds_is_stopped).
        NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
        [nc addObserverForName:GCControllerDidConnectNotification object:nil queue:nil
                    usingBlock:^(NSNotification *note) { ds_notified(note, ds_came); }];
        [nc addObserverForName:GCControllerDidDisconnectNotification object:nil queue:nil
                    usingBlock:^(NSNotification *note) { ds_notified(note, ds_went); }];
        [nc addObserverForName:NSApplicationDidBecomeActiveNotification object:nil queue:nil
                    usingBlock:^(NSNotification *note) { (void)note; ds_set_active(YES); }];
        [nc addObserverForName:NSApplicationDidResignActiveNotification object:nil queue:nil
                    usingBlock:^(NSNotification *note) { (void)note; ds_set_active(NO); }];
        // The Mac goes to sleep: no rumble is left on. The title's next one is played again.
        [[[NSWorkspace sharedWorkspace] notificationCenter]
            addObserverForName:NSWorkspaceWillSleepNotification object:nil queue:nil
                    usingBlock:^(NSNotification *note) {
            (void)note;
            os_unfair_lock_lock(&ds_lock);
            ds_wishes.low = ds_wishes.high = ds_wishes.lt = ds_wishes.rt = 0.0f;
            ds_say(0, 0);
            ds_motors_dirty = YES;
            os_unfair_lock_unlock(&ds_lock);
        }];

        ds_initialized = YES;
        atomic_store_explicit(&ds_inited_fast, 1, memory_order_release);
        ds_ask_focus();
        dispatch_async(ds_queue, ^{
            @autoreleasepool {
                uint64_t now = ds_clock_ms();
                ds_look_often(now);
                ds_set_timer(now);
                ds_ask_list();
            }
        });
        dispatch_resume(ds_timer);
    }
    os_unfair_lock_unlock(&ds_life_lock);
    return YES;
}

static void ds_shutdown(void)
{
    os_unfair_lock_lock(&ds_life_lock);
    int already = atomic_exchange_explicit(&ds_stopped, 1, memory_order_acq_rel);
    BOOL was_inited = ds_initialized;
    os_unfair_lock_unlock(&ds_life_lock);
    if (already || !was_inited) return;

    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    dispatch_async(ds_queue, ^{
        dispatch_source_cancel(ds_timer);
        WinMacDSOutputs *o = ds_outputs;
        ds_current = nil;
        ds_outputs = nil;
        [ds_pads removeAllObjects];
        if (o) ds_outputs_close(o, YES, ^{ dispatch_semaphore_signal(done); });
        else dispatch_semaphore_signal(done);
    });
    // The rumble gets the time to stop; a system that does not answer does not hold the end up.
    dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, DS_SHUTDOWN_MS * NSEC_PER_MSEC));
}

// The title is about to look (WINMAC_INPUT_FRESH): the one that is read is read now and not with the next tick. That takes some hundredths of a
// millisecond; should the queue be busy for longer, what the last tick saw has to do.
static void ds_read_now(void)
{
    os_unfair_lock_lock(&ds_lock);
    const BOOL there = ds_connected;
    os_unfair_lock_unlock(&ds_lock);
    if (!there) return;
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    dispatch_async(ds_queue, ^{
        @autoreleasepool { ds_tick(); }
        dispatch_semaphore_signal(done);
    });
    dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_MSEC));
}

// Whether a controller is read here. For the mouse and keys that Steam makes of the same one (metal-bridge.sh).
int wm_pad_read(void)
{
    os_unfair_lock_lock(&ds_lock);
    const BOOL there = ds_connected != 0;
    os_unfair_lock_unlock(&ds_lock);
    return there;
}

NTSTATUS wm_dualsense_call(void *p)
{
    wm_dualsense_args *a = (wm_dualsense_args *)p;
    if (!a) return 0;

    if (a->op == DS_OP_SHUTDOWN && !ds_is_stopped()) {
        ds_shutdown();
        a->connected = 0;
        a->ok = 1;
        return 0;
    }

    // After a shutdown nothing starts again and nothing torn down is touched.
    if (!ds_ensure_init()) {
        a->connected = 0;
        a->ok = 0;
        return 0;
    }

    switch (a->op) {
    case DS_OP_POLL:
        if (a->flags & DS_POLL_ANY) atomic_store_explicit(&ds_any_ms, ds_clock_ms(), memory_order_relaxed);
        if (a->flags & DS_POLL_EVERY) atomic_store_explicit(&ds_every, 1, memory_order_relaxed);
        atomic_store_explicit(&ds_more, (a->flags & DS_POLL_MORE) != 0, memory_order_relaxed);
        if (a->flags & DS_POLL_NOW) ds_read_now();
        os_unfair_lock_lock(&ds_lock);
        a->connected     = ds_connected;
        a->buttons       = ds_latest.buttons;
        a->left_trigger  = ds_latest.lt;
        a->right_trigger = ds_latest.rt;
        a->left_x        = ds_latest.lx;
        a->left_y        = ds_latest.ly;
        a->right_x       = ds_latest.rx;
        a->right_y       = ds_latest.ry;
        a->seq           = ds_seq;
        a->flags         = (a->flags & 0xFFu) | ds_kind << 8;
        os_unfair_lock_unlock(&ds_lock);
        a->ok = 1;
        return 0;

    case DS_OP_RUMBLE:
        os_unfair_lock_lock(&ds_lock);
        ds_wishes.low  = ds_clamp01(a->motor_low);
        ds_wishes.high = ds_clamp01(a->motor_high);
        ds_wishes.lt   = ds_clamp01(a->motor_lt);
        ds_wishes.rt   = ds_clamp01(a->motor_rt);
        ds_motors_dirty = YES;
        a->connected = ds_connected;
        os_unfair_lock_unlock(&ds_lock);
        a->ok = 1;
        return 0;

    case DS_OP_CONFIG:
        os_unfair_lock_lock(&ds_lock);
        if (a->flags & DS_CFG_LIGHT) {
            ds_wishes.r = ds_clamp01(a->light_r);
            ds_wishes.g = ds_clamp01(a->light_g);
            ds_wishes.b = ds_clamp01(a->light_b);
            ds_light_set = YES;
            ds_light_dirty = YES;
        }
        if (a->flags & DS_CFG_RESIST) {
            ds_wishes.resist_lt = ds_clamp01(a->motor_lt);
            ds_wishes.resist_rt = ds_clamp01(a->motor_rt);
            ds_motors_dirty = YES;
        }
        a->connected = ds_connected;
        os_unfair_lock_unlock(&ds_lock);
        a->ok = 1;
        return 0;

    case DS_OP_TRIGGERS:
        os_unfair_lock_lock(&ds_lock);
        ds_say(ds_word(a->connected), ds_word(a->buttons));
        ds_said_ms = ds_clock_ms();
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
