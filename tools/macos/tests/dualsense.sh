#!/bin/zsh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
# What dualsense.m does when a controller goes and comes back, tried with stand-ins: controllers, haptics, light, the
# system's list, the focus. No real controller is touched, no window opens and nothing sounds or shakes: the list is
# replaced, and the two notifications have names of our own, so what the system says never arrives here.
# DualShock 4, Xbox and unknown controllers are stand-ins too: what macOS makes of a real one is not tried here.
#   tools/macos/tests/dualsense.sh            every case, in about a minute: with a DualSense alone, and again with
#                                             every controller allowed, as the starter has it (CASE+any)
#   tools/macos/tests/dualsense.sh CASE ...   these alone
set -eu
source="${0:A:h:h}/dualsense.m"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-dualsense.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT

cat > "$tmp/names.h" <<'OBJC'
#import <AppKit/AppKit.h>
#import <GameController/GameController.h>
extern NSString *const StandInCame, *const StandInWent;
#define GCControllerDidConnectNotification StandInCame
#define GCControllerDidDisconnectNotification StandInWent
OBJC
cat > "$tmp/cases.m" <<'OBJC'
#import <AppKit/AppKit.h>
#import <CoreHaptics/CoreHaptics.h>
#import <GameController/GameController.h>
#include <fcntl.h>
#include <limits.h>
#include <math.h>
#include <objc/runtime.h>
#include <os/lock.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

// As in dualsense.m.
typedef struct {
    uint64_t op, connected, buttons;
    float    left_trigger, right_trigger, left_x, left_y, right_x, right_y;
    float    motor_low, motor_high, motor_lt, motor_rt, light_r, light_g, light_b;
    uint32_t flags, seq, ok;
} Args;
extern uint32_t wm_dualsense_call(void *p);
extern int wm_guide_dualsense(void);
extern int wm_pad_read(void);
NSString *const StandInCame = @"stand-in came";
NSString *const StandInWent = @"stand-in went";

static double ms(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }
static void rest(double t) { usleep((useconds_t)(t * 1000)); }

// ---- Stand-ins ---------------------------------------------------------------------------------------------------------

// Where the system is asked for something: each of these can take its time, or never come back.
enum { PLAYER_STOP = 1, ENGINE_STOP, ENGINE_START, ENGINE_MAKE, PLAYER_MAKE, TRIGGER, LIGHT, LIST, PLACES };
static _Atomic int hangs_at, hangs_only_when_gone = 1, throws_at, takes_ms;
static _Atomic int calls[PLACES], calls_on_input;       // all of them, and those on the queue that reads the input
static _Atomic int shakes, server, engines_running, background, frame_in_front = 1, frame_asks_front, lit;
static _Atomic int app_active = 1;
static _Atomic int profiles;                            // how often a controller was asked for its profile
static _Atomic int asked_for_all;                       // and for all of its buttons
static _Atomic int told_share, share_is = -1;           // whether macOS may take pictures with Share
static _Atomic int deaf;                                // a DualSense is told its effects and does none of them
static _Atomic int no_loops, refused;                   // as on macOS 27.2.1: a player that loops is refused, and its engine is of no use then

static void system_call(int place, BOOL gone)
{
    calls[place]++;
    if (!strcmp(dispatch_queue_get_label(DISPATCH_CURRENT_QUEUE_LABEL), "winmac.dualsense")) calls_on_input++;
    if (takes_ms && place != LIST) rest(takes_ms);
    if (hangs_at == place && (gone || !hangs_only_when_gone)) for (;;) sleep(1000);
    if (throws_at == place && (gone || !hangs_only_when_gone)) [NSException raise:@"StandIn" format:@"refused"];
}

typedef struct Pad Pad;
enum { NONE, GENERAL, OWN, SHOCK, XBOX, KINDS };    // the profile the system gives a controller; OWN: a DualSense's
@interface Input : NSObject {
@public
    _Atomic float v; Pad *pad; Input *x, *y, *up, *down, *left, *right; float seen;
    _Atomic int mode; _Atomic float strength;       // a trigger's: 0 off, 1 it buzzes, 2 it is hard to pull, 3 to 5 as op 4
    float zones[10], from, to, speed;               // says: a stop that gives way, resistance and vibration in each zone
    _Atomic float red, green, blue;                 // the light's
}
@end
@interface Haptics : NSObject { @public Pad *pad; }
@end
static NSMutableArray *engines;      // all of them that were ever made
@interface Engine : NSObject { @public Pad *pad; BOOL running, broken; }
@property (copy) dispatch_block_t resetHandler;
@property (copy) void (^stoppedHandler)(NSInteger);
@property BOOL playsHapticsOnly, autoShutdownEnabled;
@end
@interface Player : NSObject { @public Pad *pad; BOOL playing; int of; double began; }
@property BOOL loopEnabled;
@end
static NSMutableArray *players;      // and all of the players that there are

struct Pad {
    id controller, profile[KINDS];
    _Atomic int kind;
    _Atomic int gone;
    Input *in[21], *lt, *rt, *ls, *rs, *dpad;
    Haptics *haptics;
    NSString *_Atomic category;
    Input *light;
    NSDictionary *_Atomic lands;        // what macOS has put where (System Settings, Game Controllers); nil: nothing
};

@implementation Input
- (float)value
{
    // Without background events the framework itself holds back what comes while it takes the app for one not in front.
    if (!frame_asks_front || background || frame_in_front) seen = v;
    return seen;
}
- (BOOL)isPressed { return self.value > 0; }
- (void)setPreferredSystemGestureState:(GCSystemGestureState)s { told_share++; share_is = (int)s; }
- (id)xAxis { return x; }
- (id)yAxis { return y; }
- (id)up { return up; }
- (id)down { return down; }
- (id)left { return left; }
- (id)right { return right; }
- (void)be:(int)m with:(float)s { system_call(TRIGGER, pad->gone); strength = s; mode = m; }
- (GCDualSenseAdaptiveTriggerMode)mode { return deaf || !mode ? GCDualSenseAdaptiveTriggerModeOff : GCDualSenseAdaptiveTriggerModeFeedback; }
- (void)setModeOff { [self be:0 with:0]; }
- (void)setModeVibrationWithStartPosition:(float)p amplitude:(float)a frequency:(float)f { [self be:1 with:a]; }
- (void)setModeFeedbackWithStartPosition:(float)p resistiveStrength:(float)s { [self be:2 with:s]; }
- (void)setModeWeaponWithStartPosition:(float)p endPosition:(float)e resistiveStrength:(float)s { from = p; to = e; [self be:3 with:s]; }
- (void)setModeFeedbackWithResistiveStrengths:(GCDualSenseAdaptiveTriggerPositionalResistiveStrengths)s
{
    memcpy(zones, s.values, sizeof zones);
    [self be:4 with:0];
}
- (void)setModeVibrationWithAmplitudes:(GCDualSenseAdaptiveTriggerPositionalAmplitudes)s frequency:(float)f
{
    memcpy(zones, s.values, sizeof zones);
    speed = f;
    [self be:5 with:0];
}
- (void)setColor:(GCColor *)c
{
    system_call(LIGHT, pad->gone);
    red = c.red; green = c.green; blue = c.blue;
    lit++;
}
@end

@implementation Haptics
- (NSSet *)supportedLocalities
{
    return [NSSet setWithObjects:GCHapticsLocalityDefault, GCHapticsLocalityHandles, GCHapticsLocalityLeftHandle,
                                 GCHapticsLocalityRightHandle, nil];
}
- (id)createEngineWithLocality:(id)l
{
    system_call(ENGINE_MAKE, pad->gone);
    Engine *e = [[Engine new] autorelease];
    e->pad = pad;
    @synchronized (engines) { [engines addObject:[NSValue valueWithNonretainedObject:e]]; }
    return e;
}
@end

@implementation Engine
- (BOOL)startAndReturnError:(NSError **)e
{
    system_call(ENGINE_START, pad->gone);
    if (pad->gone || broken) { if (e) *e = [NSError errorWithDomain:@"stand-in" code:-4811 userInfo:nil]; return NO; }
    if (!running) engines_running++;
    running = YES;
    return YES;
}
- (void)stopWithCompletionHandler:(void (^)(NSError *))done
{
    system_call(ENGINE_STOP, pad->gone);
    if (running) engines_running--;
    running = NO;
    void (^then)(NSError *) = [done copy];
    dispatch_async(dispatch_get_global_queue(0, 0), ^{ if (then) then(nil); [then release]; });
}
- (id)createPlayerWithPattern:(id)p error:(NSError **)e
{
    system_call(PLAYER_MAKE, pad->gone);
    if (broken) { if (e) *e = [NSError errorWithDomain:@"stand-in" code:-4810 userInfo:nil]; return nil; }
    Player *pl = [[Player new] autorelease];
    pl->pad = pad;
    pl->of = server;
    @synchronized (players) { [players addObject:[NSValue valueWithNonretainedObject:pl]]; }
    return pl;
}
- (id)createAdvancedPlayerWithPattern:(id)p error:(NSError **)e
{
    if (!no_loops) return [self createPlayerWithPattern:p error:e];
    system_call(PLAYER_MAKE, pad->gone);
    refused++;
    broken = YES;
    if (_resetHandler) _resetHandler();         // the connection to the service breaks
    if (e) *e = [NSError errorWithDomain:NSCocoaErrorDomain code:4097 userInfo:nil];
    return nil;
}
- (void)dealloc
{
    @synchronized (engines) { [engines removeObject:[NSValue valueWithNonretainedObject:self]]; }
    [_resetHandler release];
    [_stoppedHandler release];
    [super dealloc];
}
@end

@implementation Player
- (BOOL)works { return !pad->gone && of == server; }
- (BOOL)shakes { return playing && self.works && (self.loopEnabled || ms() - began < DS_EVENT); }
- (BOOL)startAtTime:(NSTimeInterval)t error:(NSError **)e { began = ms(); return playing = self.works; }
- (void)dealloc
{
    @synchronized (players) { [players removeObject:[NSValue valueWithNonretainedObject:self]]; }
    [super dealloc];
}
- (BOOL)stopAtTime:(NSTimeInterval)t error:(NSError **)e { system_call(PLAYER_STOP, pad->gone); playing = NO; return YES; }
- (BOOL)sendParameters:(NSArray *)p atTime:(NSTimeInterval)t error:(NSError **)e
{
    if (self.shakes) shakes++;
    return self.works;
}
@end
// How many of them can be felt
static int felt(void)
{
    int n = 0;
    @synchronized (players) { for (NSValue *v in players) n += [(Player *)v.nonretainedObjectValue shakes]; }
    return n;
}

// The methods of a controller and of its profiles; they are put into subclasses of the real classes (make_class), which
// dualsense.m asks for. Their instances never run the framework's own init or dealloc.
static Pad *pad_of(id o) { return *(Pad **)object_getIndexedIvars(o); }
@interface Methods : NSObject
@end
@implementation Methods
- (id)extendedGamepad { Pad *p = pad_of(self); profiles++; return p->profile[p->kind]; }
- (id)haptics { return pad_of(self)->haptics; }
- (id)light { return pad_of(self)->light; }
- (id)vendorName { return @"stand-in"; }
- (id)productCategory { return pad_of(self)->category; }
- (id)handlerQueue { return nil; }
- (void)setHandlerQueue:(id)q { }
- (id)buttonMenu { return pad_of(self)->in[0]; }
- (id)buttonOptions { return pad_of(self)->in[1]; }
- (id)buttonA { return pad_of(self)->in[2]; }
- (id)buttonB { return pad_of(self)->in[3]; }
- (id)buttonX { return pad_of(self)->in[4]; }
- (id)buttonY { return pad_of(self)->in[5]; }
- (id)leftShoulder { return pad_of(self)->in[10]; }
- (id)rightShoulder { return pad_of(self)->in[11]; }
- (id)leftThumbstickButton { return pad_of(self)->in[12]; }
- (id)rightThumbstickButton { return pad_of(self)->in[13]; }
- (id)touchpadButton
{
    // An Xbox controller has none, and the real class does not know the question.
    if ([self isKindOfClass:[GCXboxGamepad class]]) [NSException raise:@"StandIn" format:@"no touchpad"];
    return pad_of(self)->in[14];
}
- (id)buttons
{
    static NSString *names[5];
    if (!names[0]) {
        names[4] = GCInputXboxPaddleFour; names[3] = GCInputXboxPaddleThree; names[2] = GCInputXboxPaddleTwo;
        names[1] = GCInputXboxPaddleOne; names[0] = GCInputButtonShare;
    }
    asked_for_all++;
    NSMutableDictionary *all = [NSMutableDictionary dictionary];
    for (int i = 0; i < 5; i++) if (pad_of(self)->in[16 + i]) [all setObject:pad_of(self)->in[16 + i] forKey:names[i]];
    return all;
}
- (id)dpad { return pad_of(self)->dpad; }
- (id)leftThumbstick { return pad_of(self)->ls; }
- (id)rightThumbstick { return pad_of(self)->rs; }
- (id)leftTrigger { return pad_of(self)->lt; }
- (id)rightTrigger { return pad_of(self)->rt; }
- (BOOL)hasRemappedElements { return pad_of(self)->lands != nil; }
- (id)mappedElementAliasForPhysicalInputName:(NSString *)name { return [pad_of(self)->lands objectForKey:name] ?: name; }
@end

static id make(Class of, Pad *p)
{
    static NSMutableDictionary *made;
    if (!made) made = [NSMutableDictionary new];
    Class c = [made objectForKey:NSStringFromClass(of)];
    if (!c) {
        c = objc_allocateClassPair(of, [[@"StandIn" stringByAppendingString:NSStringFromClass(of)] UTF8String], 0);
        unsigned n = 0;
        Method *m = class_copyMethodList([Methods class], &n);
        while (n--) class_addMethod(c, method_getName(m[n]), method_getImplementation(m[n]), method_getTypeEncoding(m[n]));
        free(m);
        objc_registerClassPair(c);
        [made setObject:c forKey:NSStringFromClass(of)];
    }
    id o = class_createInstance(c, sizeof p);
    *(Pad **)object_getIndexedIvars(o) = p;
    return o;
}

static Input *input(Pad *p) { Input *i = [Input new]; i->pad = p; return i; }
static Input *stick(Pad *p)
{
    Input *s = input(p);
    s->x = input(p); s->y = input(p); s->up = input(p); s->down = input(p); s->left = input(p); s->right = input(p);
    return s;
}

static Pad *new_pad(int kind)
{
    Pad *p = calloc(1, sizeof *p);
    p->controller = make([GCController class], p);
    p->profile[GENERAL] = make([GCExtendedGamepad class], p);
    p->profile[OWN] = make([GCDualSenseGamepad class], p);
    p->profile[SHOCK] = make([GCDualShockGamepad class], p);
    p->profile[XBOX] = make([GCXboxGamepad class], p);
    p->kind = kind;
    p->category = kind == SHOCK ? @"DualShock 4" : kind == XBOX ? @"Xbox One" : @"DualSense";
    for (int i = 0; i < 21; i++) p->in[i] = input(p);
    p->lt = input(p); p->rt = input(p); p->light = input(p);
    p->ls = stick(p); p->rs = stick(p); p->dpad = stick(p);
    p->haptics = [Haptics new];
    p->haptics->pad = p;
    return p;
}

// The system's list.
static os_unfair_lock list_lock = OS_UNFAIR_LOCK_INIT;
static NSMutableArray *list;
static id stand_in_controllers(id self, SEL s)
{
    system_call(LIST, YES);
    os_unfair_lock_lock(&list_lock);
    NSArray *l = [[list copy] autorelease];
    os_unfair_lock_unlock(&list_lock);
    return l;
}
static void listed(Pad *p, BOOL yes)
{
    os_unfair_lock_lock(&list_lock);
    [list removeObjectIdenticalTo:p->controller];
    if (yes) [list addObject:p->controller];
    os_unfair_lock_unlock(&list_lock);
}
static BOOL stand_in_background(id self, SEL s) { return background; }
static void stand_in_set_background(id self, SEL s, BOOL on) { background = on; }
static void replace(Class c, SEL s, IMP with) { method_setImplementation(class_getClassMethod(c, s), with); }

@interface App : NSObject
@end
@implementation App
- (BOOL)isActive { return app_active; }
@end

// AppKit posts on the main thread, the framework on one of its own (seen on macOS 27.2).
static dispatch_queue_t framework;
static void post(dispatch_queue_t on, NSString *name, id object)
{
    NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
    dispatch_async(on, ^{ [nc postNotificationName:name object:object]; });
}
static void say_came(Pad *p) { post(framework, StandInCame, p->controller); }
static void say_went(Pad *p) { post(framework, StandInWent, p->controller); }
static void comes(Pad *p) { p->gone = 0; listed(p, YES); say_came(p); }
static void goes(Pad *p) { p->gone = 1; listed(p, NO); say_went(p); }
static void focus(BOOL on, BOOL said)
{
    app_active = on;
    NSString *name = on ? NSApplicationDidBecomeActiveNotification : NSApplicationDidResignActiveNotification;
    if (said) post(dispatch_get_main_queue(), name, nil);
}

// ---- The title's side: a call every 8 ms, as gameinput.rs does ---------------------------------------------------------

static _Atomic int connected, buttons, lost, still_us;     // `lost`: how often connected went away
static _Atomic float left_x;
static Args latest;                                        // the last answer, for one that stands still
enum { GRIPS = 2 };                                        // `rumbles`: 1 with L2, 2 without
enum { WHILE_ASKED = 1, FOR_GOOD = 2 };                    // `any`: not only a DualSense will do (WINMAC_PAD_RESCUE,
static _Atomic int rumbles, polling = 1, polls, any, away; // WINMAC_NATIVE_PADS); `away`: nobody asks

static void *poll_thread(void *u)
{
    uint32_t seq = 0;
    double moved = ms(), t = 0;
    while (polling) {
        while (away) rest(8);
        Args a = { .flags = (uint32_t)any };
        wm_dualsense_call(&a);
        polls++;
        if (connected && !a.connected) lost++;
        connected = a.connected != 0;
        buttons = (int)a.buttons;
        left_x = a.left_x;
        latest = a;
        if (a.seq != seq || !connected) { seq = a.seq; moved = ms(); }
        else if ((ms() - moved) * 1000 > still_us) still_us = (int)((ms() - moved) * 1000);
        if (rumbles && ms() - t > 33) {
            static int n;
            float l = 0.2f + 0.1f * (n++ % 5);
            Args r = { .op = 1, .motor_low = l, .motor_high = l, .motor_lt = rumbles == GRIPS ? 0 : l };
            wm_dualsense_call(&r);
            t = ms();
        }
        rest(8);
    }
    return NULL;
}

static BOOL within(double limit, BOOL (^is)(void))
{
    for (double end = ms() + limit; ms() < end; rest(2)) if (is()) return YES;
    return is();
}
static BOOL is_connected(BOOL yes, double limit) { return within(limit, ^BOOL { return connected == yes; }); }

// Somebody presses A until the title sees it: the time it took, or -1 when it never did.
static double press(Pad *p, double limit)
{
    double from = ms();
    while (ms() - from < limit) {
        p->in[2]->v = 1;
        BOOL seen = within(100, ^BOOL { return (buttons & 4) != 0; });
        double took = ms() - from;
        p->in[2]->v = 0;
        if (seen) return within(300, ^BOOL { return !(buttons & 4); }) ? took : -1;
        rest(100);
    }
    return -1;
}

// ---- Cases -------------------------------------------------------------------------------------------------------------

#define LONG 4000.0
static const char *why = "";
static double answer = -1;
static BOOL comes_back(Pad *p, double limit)
{
    answer = press(p, LONG);
    if (answer < 0) { why = "no input within 4 s"; return NO; }
    if (answer > limit) { why = "input too late"; return NO; }
    return YES;
}
#define NEED(x, text) do { if (!(x)) { why = text; return NO; } } while (0)

// One controller, in use, with rumble.
static Pad *playing(void)
{
    Pad *p = new_pad(OWN);
    comes(p);
    rumbles = 1;
    if (press(p, LONG) < 0) { printf("FAIL: not even the first connect works\n"); exit(1); }
    within(1000, ^BOOL { return shakes > 0; });
    return p;
}

static BOOL same_object(void)
{
    Pad *a = playing();
    NEED(wm_guide_dualsense(), "missing DualSense legend");
    NEED(wm_pad_read(), "it is read, and the bridge does not know");
    goes(a);
    rest(80);
    NEED(wm_guide_dualsense(), "the guide changed during the cable grace period");
    NEED(is_connected(NO, 1000), "the disconnect never showed");
    NEED(!wm_guide_dualsense(), "stale DualSense legend");
    NEED(!wm_pad_read(), "it is gone, and the bridge does not know");
    rest(300);
    comes(a);
    NEED(comes_back(a, 300), why);
    return wm_guide_dualsense() != 0;
}
static BOOL new_object(void)
{
    Pad *a = playing(), *b = new_pad(OWN);
    goes(a);
    NEED(is_connected(NO, 1000), "the disconnect never showed");
    rest(300);
    comes(b);
    return comes_back(b, 300);
}
static BOOL connect_first(void)
{
    Pad *a = playing(), *b = new_pad(OWN);
    a->gone = 1;
    comes(b);
    rest(60);
    goes(a);
    return comes_back(b, 300);
}
static BOOL connect_first_list_late(void)
{
    Pad *a = playing(), *b = new_pad(OWN);
    a->gone = 1;
    say_came(b);
    rest(20);
    goes(a);
    rest(200);
    listed(b, YES);
    return comes_back(b, 300);
}
static BOOL connect_first_same_object(void)
{
    Pad *a = playing();
    say_came(a);
    say_went(a);
    return comes_back(a, 1500);
}
static BOOL connect_first_same_object_list_late(void)
{
    Pad *a = playing();
    say_came(a);
    goes(a);
    a->gone = 0;
    rest(150);
    listed(a, YES);
    return comes_back(a, 1500);
}
static BOOL disconnect_unsaid(void)
{
    Pad *a = playing(), *b = new_pad(OWN);
    a->gone = 1;
    listed(a, NO);
    rest(300);
    comes(b);
    return comes_back(b, 300);
}
static BOOL connect_unsaid(void)
{
    Pad *a = playing(), *b = new_pad(OWN);
    goes(a);
    rest(300);
    listed(b, YES);
    return comes_back(b, 1500);
}
static BOOL old_one_stays_listed(void)
{
    // The list still names the old one when the new one comes, and the old one's last reading has the stick held.
    Pad *a = playing(), *b = new_pad(OWN);
    a->ls->x->v = 1;
    rest(50);
    a->gone = 1;
    say_went(a);
    rest(100);
    comes(b);
    rest(200);
    NEED(comes_back(b, 300), why);
    NEED(left_x == 0, "the old one's stick is still held");
    listed(a, NO);
    rest(600);
    return comes_back(b, 300);
}
static BOOL old_one_never_leaves(void)
{
    // Neither the list nor a notification says that the old one went.
    Pad *a = playing(), *b = new_pad(OWN);
    a->ls->x->v = 1;
    rest(50);
    a->gone = 1;
    comes(b);
    NEED(comes_back(b, 600), why);
    NEED(left_x == 0, "the old one's stick is still held");
    return YES;
}
static BOOL gone_but_listed(void)
{
    // It went with the stick held, its disconnect was said, and the list names it all the same.
    Pad *a = playing();
    a->ls->x->v = 1;
    rest(50);
    a->gone = 1;
    say_went(a);
    rest(100);
    NEED(!within(2000, ^BOOL { return left_x != 0; }), "the stick is still held");
    a->gone = 0;
    a->ls->x->v = 0;
    return comes_back(a, 300);
}
static BOOL list_always_empty(void)
{
    Pad *a = new_pad(OWN), *b = new_pad(OWN);
    rumbles = 1;
    say_came(a);
    NEED(press(a, LONG) >= 0, "the first one never came");
    rest(1200);
    NEED(connected && !lost, "dropped because the list does not name it");
    a->gone = 1;
    say_went(a);
    NEED(is_connected(NO, 1000), "the disconnect never showed");
    say_came(b);
    return comes_back(b, 300);
}
static BOOL general_first(void)
{
    // Named as a controller of no known kind, and as a DualSense only half a second later. Nobody says so.
    Pad *a = playing(), *b = new_pad(GENERAL);
    b->category = @"HID";
    goes(a);
    rest(300);
    comes(b);
    rest(500);
    b->category = @"DualSense";
    b->kind = OWN;
    return comes_back(b, 600);
}
static BOOL general_for_good(void)
{
    Pad *a = playing(), *b = new_pad(GENERAL);
    goes(a);
    rest(300);
    comes(b);
    return comes_back(b, 300);
}
static BOOL without_profile_first(void)
{
    Pad *a = playing(), *b = new_pad(NONE);
    goes(a);
    rest(300);
    comes(b);
    rest(500);
    b->kind = OWN;
    return comes_back(b, 600);
}
static BOOL profile_away_for_a_moment(void)
{
    Pad *a = playing();
    a->kind = NONE;
    rest(100);
    a->kind = OWN;
    return comes_back(a, 600);
}
static BOOL focus_away_and_back(void)
{
    // The PS button turns the controller on and opens something of the system's, which has the focus for a while.
    Pad *a = playing(), *b = new_pad(OWN);
    goes(a);
    rest(300);
    comes(b);
    focus(NO, YES);
    rest(200);
    b->in[2]->v = 1;
    rest(200);
    NEED(!(buttons & 4), "the title gets input that is not for it");
    b->in[2]->v = 0;
    focus(YES, YES);
    return comes_back(b, 300);
}
static BOOL focus_back_unsaid(void)
{
    Pad *a = playing(), *b = new_pad(OWN);
    focus(NO, YES);
    goes(a);
    rest(300);
    comes(b);
    rest(100);
    focus(YES, NO);
    return comes_back(b, 1000);
}
static BOOL framework_takes_us_for_background(void)
{
    // AppKit says that we are active, the framework holds the input back all the same (shouldMonitorBackgroundEvents off).
    Pad *a = playing(), *b = new_pad(OWN);
    goes(a);
    rest(300);
    frame_asks_front = 1;
    frame_in_front = 0;
    comes(b);
    return comes_back(b, 600);
}
static BOOL hung(int place)
{
    Pad *a = playing(), *b = new_pad(OWN);
    hangs_at = place;
    goes(a);
    is_connected(NO, 1000);
    BOOL showed = !connected;
    rest(300);
    comes(b);
    NEED(comes_back(b, 300), why);
    NEED(showed, "the disconnect never showed");
    return YES;
}
static BOOL hung_player_stop(void) { return hung(PLAYER_STOP); }
static BOOL hung_engine_stop(void) { return hung(ENGINE_STOP); }
static BOOL hung_trigger_off(void) { return hung(TRIGGER); }
static BOOL hung_list(void) { return hung(LIST); }
static BOOL hung_engine_start(void)
{
    // The rumble goes on while the controller goes: the engine is started again, and that never comes back.
    Pad *a = new_pad(OWN), *b = new_pad(OWN);
    comes(a);
    NEED(press(a, LONG) >= 0, "the first one never came");
    a->gone = 1;
    hangs_at = ENGINE_START;
    rumbles = 1;
    within(1000, ^BOOL { return calls[ENGINE_START] > 0; });
    goes(a);
    BOOL showed = is_connected(NO, 1000);
    rest(300);
    comes(b);
    NEED(comes_back(b, 300), why);
    NEED(showed, "the disconnect never showed");
    return YES;
}
static BOOL hung_new(int place)
{
    // It is the new controller that does not answer.
    Pad *a = playing(), *b = new_pad(OWN);
    goes(a);
    rest(300);
    hangs_only_when_gone = 0;
    hangs_at = place;
    comes(b);
    return comes_back(b, 300);
}
static BOOL hung_new_engine(void) { return hung_new(ENGINE_MAKE); }
static BOOL hung_new_player(void) { return hung_new(PLAYER_MAKE); }
static BOOL hung_new_trigger(void) { return hung_new(TRIGGER); }
static BOOL hung_new_light(void)
{
    Args c = { .op = 3, .light_b = 0.25f, .flags = 1 };
    wm_dualsense_call(&c);
    return hung_new(LIGHT);
}
static BOOL haptics_throw(void)
{
    // An exception nobody catches ends the whole process, and the progress with it.
    Pad *a = playing(), *b = new_pad(OWN);
    throws_at = PLAYER_STOP;
    goes(a);
    rest(300);
    comes(b);
    return comes_back(b, 300);
}
static BOOL slow_haptics(void)
{
    // Every request takes 60 ms: the input does not wait for it.
    Pad *a = playing();
    takes_ms = 60;
    still_us = 0;
    rest(800);
    rumbles = 0;
    rest(300);
    rumbles = 1;
    rest(500);
    NEED(still_us < 40000, "the input stands still while the rumble is asked for");
    return comes_back(a, 300);
}
static BOOL two_controllers(void)
{
    // The one that is used is read, whichever came first.
    Pad *a = playing(), *b = new_pad(OWN);
    comes(b);
    rest(300);
    NEED(comes_back(b, 600), why);
    rest(300);
    NEED(comes_back(a, 600), why);
    rest(300);
    goes(a);
    rest(100);
    NEED(comes_back(b, 300), why);
    NEED(!lost, "the title saw a disconnect in between");
    return YES;
}
static BOOL another_kind_too(void)
{
    // A pad that is no DualSense is not ours.
    Pad *a = playing(), *b = new_pad(GENERAL);
    b->category = @"Xbox One";
    comes(b);
    rest(100);
    b->in[2]->v = 1;
    rest(200);
    NEED(!(buttons & 4), "a pad that is no DualSense is read");
    b->in[2]->v = 0;
    goes(a);
    NEED(is_connected(NO, 1000), "the disconnect never showed");
    comes(a);
    return comes_back(a, 300);
}
static BOOL another_kind_will_do(void)
{
    // Asked for any controller, it reads the other kind too, and one that is there already as well.
    Pad *a = new_pad(GENERAL), *b = new_pad(OWN);
    a->category = @"Xbox One";
    comes(a);
    rest(300);
    NEED(!connected, "a pad that is no DualSense is read unasked");
    any = WHILE_ASKED;
    NEED(comes_back(a, 1500), why);
    comes(b);
    rest(300);
    NEED(comes_back(b, 600), why);
    goes(b);
    rest(100);
    return comes_back(a, 300);
}
static BOOL nobody_asks(void)
{
    // Any will do, and then nobody asks any more: it is let go, and read again when somebody does.
    any = WHILE_ASKED;
    Pad *a = playing();
    away = 1;
    rest(3000);
    int before = profiles;
    rest(500);
    NEED(profiles - before < 5, "it is read all the same");
    NEED(within(500, ^BOOL { return engines_running == 0; }), "its rumble goes on");
    away = 0;
    return comes_back(a, 1500);
}

// Any will do for good (WINMAC_NATIVE_PADS=any): DualShock 4, Xbox and whatever else macOS knows, with no DualSense about.
// The title gets the lower half.
static BOOL says(uint64_t what) { return within(300, ^BOOL { return (uint32_t)latest.buttons == what; }); }
static BOOL also(uint64_t what) { return within(300, ^BOOL { return latest.buttons >> 32 == what; }); }
static BOOL is_a(uint32_t kind) { return within(1500, ^BOOL { return latest.flags >> 8 == kind; }); }
static BOOL every_part(Pad *p)
{
    // Menu, View, A, B, X, Y, the shoulders and the sticks pressed; the bit of each is its place in the list.
    static const int at[] = { 0, 1, 2, 3, 4, 5, 10, 11, 12, 13 };
    for (int i = 0; i < (int)(sizeof at / sizeof *at); i++) {
        Input *b = p->in[at[i]];
        if (!b) continue;
        b->v = 1;
        NEED(says(1ull << at[i]), "a button is another one");
        b->v = 0;
        NEED(says(0), "a button stays down");
    }
    Input *cross[] = { p->dpad->up, p->dpad->down, p->dpad->left, p->dpad->right };
    for (int i = 0; i < 4; i++) {
        cross[i]->v = 1;
        NEED(says(1ull << (6 + i)), "the cross points elsewhere");
        cross[i]->v = 0;
        NEED(says(0), "the cross stays down");
    }
    p->lt->v = 0.25f; p->rt->v = 0.75f;
    p->ls->x->v = -0.5f; p->ls->y->v = 0.5f; p->rs->x->v = 0.125f; p->rs->y->v = -1;
    NEED(within(300, ^BOOL { return latest.left_trigger == 0.25f && latest.right_trigger == 0.75f && latest.left_x == -0.5f &&
                                    latest.left_y == 0.5f && latest.right_x == 0.125f && latest.right_y == -1; }),
         "a trigger or a stick says something else");
    p->lt->v = p->rt->v = p->ls->x->v = p->ls->y->v = p->rs->x->v = p->rs->y->v = 0;
    return YES;
}
static BOOL another_brand(int kind)
{
    // Not read unasked. Asked for, all of its parts arrive, it rumbles, and it comes back like a DualSense.
    Pad *a = new_pad(kind), *b = new_pad(kind);
    if (kind == GENERAL) a->category = b->category = @"HID";
    comes(a);
    a->in[2]->v = 1;
    rest(400);
    NEED(!connected && !buttons, "read unasked");
    a->in[2]->v = 0;
    any = FOR_GOOD;
    NEED(comes_back(a, 1500), why);
    NEED(every_part(a), why);
    NEED(!wm_guide_dualsense(), "a non-DualSense advertised DualSense prompts");
    NEED(wm_pad_read(), "another controller is read, and the bridge does not know");
    if (kind == SHOCK) {
        a->in[14]->v = 1;
        NEED(says(2), "the touchpad is not View");
        a->in[14]->v = 0;
    }
    rumbles = 1;
    NEED(within(1000, ^BOOL { return shakes > 0; }), "no rumble");
    NEED(!calls[TRIGGER], "asked for a DualSense's triggers");
    goes(a);
    NEED(is_connected(NO, 1000), "the disconnect never showed");
    rest(300);
    comes(a);
    NEED(comes_back(a, 300), why);
    goes(a);
    rest(100);
    comes(b);
    lost = 0;
    NEED(comes_back(b, 300), why);
    NEED(!lost, "the title saw a disconnect");
    return YES;
}
static BOOL kinds(void)
{
    // What each one is, by its name or else by its profile, also while one takes over from another.
    static const struct { int profile; NSString *name; uint32_t kind; } all[] = {
        { OWN, @"DualSense", 1 }, { OWN, @"DualSense Edge", 1 }, { GENERAL, @"DualSense", 1 },
        { SHOCK, @"DualShock 4", 2 }, { SHOCK, @"a name of tomorrow", 2 }, { GENERAL, @"DualShock 4", 2 },
        { XBOX, @"Xbox One", 3 }, { GENERAL, @"Xbox Series X", 3 }, { XBOX, @"MFi", 3 },
        { GENERAL, @"Switch Pro Controller", 4 }, { GENERAL, @"Nintendo Switch Joy-Con (L/R)", 4 },
        { GENERAL, @"MFi", 5 }, { GENERAL, @"HID", 5 }, { GENERAL, nil, 5 },
    };
    any = FOR_GOOD;
    for (int i = 0; i < (int)(sizeof all / sizeof *all); i++) {
        Pad *p = new_pad(all[i].profile);
        p->category = all[i].name;
        comes(p);
        NEED(comes_back(p, 1500), why);
        NEED(is_a(all[i].kind), all[i].name.UTF8String ?: "no name");
        if (i % 3 == 0) goes(p);        // the others stay beside the next one
    }
    // From the first reading of the one that takes over, and not only with the next look at the list.
    Pad *x = new_pad(XBOX), *s = new_pad(SHOCK);
    comes(x);
    NEED(comes_back(x, 1500), why);
    comes(s);
    NEED(comes_back(s, 1500), why);
    for (int i = 0; i < 4; i++) {
        Pad *p = i % 2 ? s : x;
        rest(400);
        p->in[2]->v = 1;
        NEED(within(1000, ^BOOL { return (latest.buttons & 4) != 0; }), "the other one does not take over");
        NEED(latest.flags >> 8 == (i % 2 ? 2 : 3), "read as what the one before it was");
        p->in[2]->v = 0;
        NEED(says(0), "it stays down");
    }
    // Named as what it is only while it is read.
    Pad *late = new_pad(GENERAL);
    late->category = @"HID";
    comes(late);
    NEED(comes_back(late, 1500) && is_a(5), "the last one is not read");
    late->category = @"DualSense";
    late->kind = OWN;
    NEED(is_a(1), "a DualSense that is named late stays another kind");
    return YES;
}
static BOOL more_buttons(void)
{
    // Share and the paddles beside the title's buttons, and which of the two View is.
    any = FOR_GOOD;
    Pad *a = new_pad(XBOX), *b = new_pad(SHOCK);
    a->in[17] = nil;                    // it has no first paddle
    comes(a);
    NEED(comes_back(a, 1500), why);
    for (int i = 16; i < 21; i++) {
        if (!a->in[i]) continue;
        a->in[i]->v = 1;
        NEED(also(4ull << (i - 16)), "Share or a paddle is another one");
        NEED(says(0), "the title gets a button that it does not know");
        a->in[i]->v = 0;
        NEED(also(0), "it stays down");
    }
    NEED(asked_for_all < 3, "its buttons are looked up again and again");
    NEED(!told_share, "Share is taken from macOS although it does nothing");
    a->in[1]->v = 1;
    NEED(says(2) && also(1), "View is not the button");
    a->in[1]->v = 0;
    comes(b);
    NEED(comes_back(b, 1500), why);
    b->in[14]->v = 1;
    NEED(says(2) && also(2), "View is not the touchpad");
    b->in[1]->v = 1;
    NEED(says(2) && also(3), "View is not both");
    b->in[1]->v = b->in[14]->v = 0;
    rest(400);
    // They are nothing: whoever presses one does not use that controller. Unless they do something (DS_POLL_MORE).
    a->in[16]->v = 1;
    NEED(!within(500, ^BOOL { return latest.flags >> 8 != 2; }), "Share takes over although it does nothing");
    a->in[16]->v = 0;
    rest(100);
    any = FOR_GOOD | 1 << 3;
    rest(50);
    a->in[16]->v = 1;
    NEED(is_a(3), "Share does something, and does not take over");
    NEED(within(1000, ^BOOL { return share_is == GCSystemGestureStateDisabled; }), "macOS takes a picture as well");
    a->in[16]->v = 0;
    any = FOR_GOOD;
    NEED(within(1000, ^BOOL { return share_is == GCSystemGestureStateEnabled; }), "macOS does not get Share back");
    NEED(comes_back(a, 300), why);
    // One that gets a profile of its own only later has the buttons of that one.
    Pad *late = new_pad(GENERAL);
    Input *share = late->in[16];
    late->in[16] = nil;
    comes(late);
    NEED(comes_back(late, 1500), why);
    late->in[16] = share;
    late->kind = OWN;
    share->v = 1;
    NEED(also(4), "the buttons of the profile before");
    share->v = 0;
    return YES;
}
static BOOL told_while_it_is_there(int kind)
{
    // A colour and how hard the triggers are count at once, and again for the next one. The title's buzz goes before that.
    any = FOR_GOOD;
    Pad *a = new_pad(kind), *b = new_pad(kind);
    comes(a);
    NEED(comes_back(a, 1500), why);
    rest(100);
    NEED(!calls[LIGHT] && !a->lt->mode && !a->rt->mode, "something is told unasked");
    Args c = { .op = 3, .light_r = 1, .light_g = 0.5f, .motor_lt = 0.25f, .motor_rt = 0.75f, .flags = 3 };
    wm_dualsense_call(&c);
    NEED(within(100, ^BOOL { return a->light->red == 1 && a->light->green == 0.5f && a->light->blue == 0; }), "no colour, or another one");
    if (kind == OWN) {
        NEED(within(100, ^BOOL { return a->lt->mode == 2 && a->lt->strength == 0.25f && a->rt->mode == 2 && a->rt->strength == 0.75f; }),
             "the triggers are not as hard as they should be");
        Args r = { .op = 1, .motor_lt = 0.5f };
        wm_dualsense_call(&r);
        NEED(within(100, ^BOOL { return a->lt->mode == 1 && a->lt->strength == 0.5f && a->rt->mode == 2; }), "the title's buzz does not go first");
        r.motor_lt = 0;
        wm_dualsense_call(&r);
        NEED(within(100, ^BOOL { return a->lt->mode == 2 && a->lt->strength == 0.25f; }), "after the buzz the trigger is soft");
        c = (Args){ .op = 3, .motor_rt = 0.5f, .flags = 2 };
        wm_dualsense_call(&c);
        NEED(within(100, ^BOOL { return !a->lt->mode && a->rt->strength == 0.5f; }), "the triggers do not change");
    } else {
        NEED(!calls[TRIGGER], "asked for a DualSense's triggers");
    }
    c = (Args){ .op = 3, .flags = 1 };
    wm_dualsense_call(&c);
    NEED(within(100, ^BOOL { return a->light->red == 0 && a->light->green == 0; }), "the light does not go off");
    goes(a);
    rest(50);
    const int before = lit;
    comes(b);
    NEED(comes_back(b, 1500), why);
    NEED(within(100, ^BOOL { return lit > before; }), "the next one is not told of the light");
    NEED(kind != OWN || within(100, ^BOOL { return b->rt->mode == 2 && b->rt->strength == 0.5f; }), "nor of its triggers");
    return YES;
}
static BOOL told_dualsense(void) { return told_while_it_is_there(OWN); }
static BOOL told_dualshock(void) { return told_while_it_is_there(SHOCK); }

// Op 4: a word for each trigger, as gameinput_triggers.rs makes them.
#define POINT(from, to, force) (1ull | (uint64_t)(from) << 4 | (uint64_t)(to) << 8 | (uint64_t)(force) << 12)
#define PUSH(zones) (4ull | (uint64_t)(zones) << 24)                                 // 0x0000000008: 8 of 8 in the first one
#define BUZZ(speed, zones) (5ull | (uint64_t)(speed) << 16 | (uint64_t)(zones) << 24)
static BOOL say(uint64_t left, uint64_t right)
{
    Args a = { .op = 4, .connected = left, .buttons = right };
    wm_dualsense_call(&a);
    return a.ok == 1;
}
static BOOL mode_is(Input *trigger, int mode) { return within(100, ^BOOL { return trigger->mode == mode; }); }
// What a DualSense makes of what macOS is told: one of eight strengths, and for a stop's ends one of its ten places. Any other
// number is between two of them, and it depends on the rounding which one it gets.
static int eighths(float strength) { return strength * 8 == (int)(strength * 8) ? (int)(strength * 8) : -1; }
static int place(float at) { return fabsf(at * 9 - roundf(at * 9)) < 0.001f ? (int)roundf(at * 9) : -1; }
static BOOL zone_is(Input *trigger, int zone, int force) { return eighths(trigger->zones[zone]) == force; }
static BOOL effects(void)
{
    Pad *a = new_pad(OWN);
    comes(a);
    NEED(comes_back(a, 1500), why);
    rest(100);
    NEED(!a->lt->mode && !a->rt->mode, "a trigger does something unasked");
    NEED(say(POINT(2, 6, 8), PUSH(0x3000000001)), "the bridge does not know the triggers' effects");
    NEED(mode_is(a->lt, 3) && place(a->lt->from) == 2 && place(a->lt->to) == 6 && eighths(a->lt->strength) == 8, "not the stop that was asked for");
    NEED(mode_is(a->rt, 4) && zone_is(a->rt, 0, 1) && zone_is(a->rt, 1, 0) && zone_is(a->rt, 8, 0) && zone_is(a->rt, 9, 3), "not that resistance");
    // Said again it goes on, and the controller hears nothing of it, also while the title rumbles.
    const int told = calls[TRIGGER];
    rumbles = GRIPS;
    for (int i = 0; i < 10; i++) { say(POINT(2, 6, 8), PUSH(0x3000000001)); rest(80); }
    rumbles = 0;
    NEED(a->lt->mode == 3 && a->rt->mode == 4, "it ends although it is said again and again");
    NEED(calls[TRIGGER] == told, "the controller is told the same again");
    say(0, BUZZ(51, 0x0000080000));
    NEED(mode_is(a->rt, 5) && a->rt->speed == 0.2f && zone_is(a->rt, 4, 8) && zone_is(a->rt, 5, 0), "not that vibration");
    NEED(mode_is(a->lt, 0), "L2 does not let go when it alone is to");
    // Every stop is where it was said to be, and each of the eight strengths is one of the controller's.
    for (int from = 0; from < 9; from++)
        for (int to = from + 1; to < 10; to++) {
            const int force = 1 + (from + to) % 8;
            say(POINT(from, to, force), PUSH(force));
            NEED(within(100, ^BOOL { return a->lt->mode == 3 && place(a->lt->from) == from && place(a->lt->to) == to && eighths(a->lt->strength) == force &&
                                            a->rt->mode == 4 && zone_is(a->rt, 0, force); }), "a stop or a strength is not the one that was said");
        }
    say(0, BUZZ(51, 0x0000080000));
    NEED(mode_is(a->rt, 5), "no vibration after the stops");
    // Nobody says it again: over, by itself, and not long after.
    NEED(within(500, ^BOOL { return !a->rt->mode; }), "a trigger stays as it is when nobody says anything any more");
    // What makes no sense is nothing.
    const uint64_t none[] = { PUSH(0), BUZZ(0, 1), BUZZ(9, 0), POINT(5, 5, 9), POINT(6, 5, 9), POINT(2, 10, 9), POINT(2, 6, 0), 2 | 1ull << 24, 3 | 1ull << 24, 15 | 1ull << 24, ~0ull };
    for (size_t i = 0; i < sizeof none / sizeof *none; i++) {
        say(PUSH(1), 0);
        NEED(mode_is(a->lt, 4), "no resistance before the nonsense");
        say(none[i], none[i]);
        NEED(mode_is(a->lt, 0) && !a->rt->mode, "nonsense does something");
    }
    // The title's own buzz goes first, and a resistance that is always wanted comes after.
    Args c = { .op = 3, .motor_lt = 0.5f, .flags = 2 }, r = { .op = 1, .motor_lt = 0.75f };
    wm_dualsense_call(&c);
    NEED(mode_is(a->lt, 2), "no lasting resistance");
    say(PUSH(1), 0);
    NEED(mode_is(a->lt, 4), "the lasting resistance goes before an effect");
    wm_dualsense_call(&r);
    NEED(mode_is(a->lt, 1), "the title's buzz does not go before an effect");
    r.motor_lt = 0;
    wm_dualsense_call(&r);
    NEED(within(500, ^BOOL { return a->lt->mode == 2 && a->lt->strength == 0.5f; }), "the lasting resistance is not back");
    return YES;
}
// How often the log says it. Its file is where this process writes what goes wrong.
static int said(const char *text)
{
    static char path[PATH_MAX], log[1 << 16];
    fflush(stderr);
    int file = fcntl(2, F_GETPATH, path) ? -1 : open(path, O_RDONLY), n = 0;
    ssize_t size = file < 0 ? 0 : read(file, log, sizeof log - 1);
    if (file >= 0) close(file);
    log[size > 0 ? size : 0] = 0;
    for (const char *at = log; (at = strstr(at, text)); at += strlen(text)) n++;
    return n;
}
static BOOL effects_answered(void)
{
    // The controller says itself what its triggers are at: once the log knows whether macOS passes the effects on.
    static const char *const good = "triggers: the controller does what they are told", *const bad = "triggers: told three times";
    for (int i = 0; i < 2; i++) {
        deaf = i;
        Pad *p = new_pad(OWN);
        comes(p);
        NEED(comes_back(p, 1500), why);
        rest(300);
        NEED(said(good) == i && !said(bad), "the log knows it before there was an effect");
        say(PUSH(1), 0);
        NEED(mode_is(p->lt, 4), "no resistance");
        say(0, 0);
        NEED(mode_is(p->lt, 0), "it does not let go");
        rest(300);
        NEED(said(good) == i && !said(bad), "an effect that was over at once counts");
        for (int n = 1; n <= 5; n++) {
            for (int k = 0; k < 4; k++) { say(n % 2 ? PUSH(1) : 0, n % 2 ? 0 : POINT(2, 6, 8)); rest(80); }
            NEED(said(good) == 1 && said(bad) == (i && n >= 3), i ? "three effects without an answer, and the log does not say so, or says it too soon or twice" :
                                                                    "the log does not say once that the controller does it");
            say(0, 0);
            NEED(mode_is(p->lt, 0) && mode_is(p->rt, 0), "a trigger does not let go");
        }
        goes(p);
        NEED(is_connected(NO, 1500), "the disconnect never showed");
    }
    NEED(!said("refused"), "the question about the triggers fails");
    return YES;
}
static BOOL light_told(void)
{
    Pad *a = new_pad(OWN);
    comes(a);
    NEED(comes_back(a, 1500), why);
    Args c = { .op = 3, .light_b = 0.25f, .flags = 1 };
    wm_dualsense_call(&c);
    NEED(within(500, ^BOOL { return a->light->blue == 0.25f; }), "no light");
    c.light_r = 1;
    wm_dualsense_call(&c);
    NEED(within(500, ^BOOL { return a->light->red == 1; }), "the light does not change");
    rest(50);
    NEED(said("light: red 0.00, green 0.00, blue 0.25") == 1 && said("native controller light: ") == 1, "the log does not say the first light once");
    return YES;
}
static BOOL effects_end(void)
{
    Pad *a = new_pad(OWN), *b = new_pad(OWN);
    comes(a);
    NEED(comes_back(a, 1500), why);
    // In the background, although it is still said.
    say(PUSH(0x8888888888), PUSH(0x8888888888));
    NEED(mode_is(a->lt, 4) && mode_is(a->rt, 4), "no resistance");
    focus(NO, YES);
    NEED(within(100, ^BOOL { say(PUSH(0x8888888888), PUSH(0x8888888888)); return !a->lt->mode && !a->rt->mode; }), "hard in the background");
    focus(YES, YES);
    NEED(within(100, ^BOOL { say(PUSH(0x8888888888), 0); return a->lt->mode == 4 && !a->rt->mode; }), "not back with the title");
    // Another one: it begins without, and the one before is let go of when it is still there.
    b->lt->mode = b->rt->mode = -1;
    comes(b);
    rest(300);
    say(PUSH(0x8888888888), 0);
    NEED(mode_is(a->lt, 4), "no resistance before the change");
    NEED(comes_back(b, 1500), why);
    NEED(mode_is(a->lt, 0), "the one that is not used any more stays hard");
    NEED(mode_is(b->lt, 0) && mode_is(b->rt, 0), "the next one gets what was said to the one before");
    say(0, PUSH(0x8888888888));
    NEED(mode_is(b->rt, 4), "the next one gets nothing at all");
    // And at the end.
    polling = 0;
    Args e = { .op = 2 };
    wm_dualsense_call(&e);
    NEED(!b->rt->mode, "hard after the end");
    NEED(!say(PUSH(1), 0) && !b->lt->mode, "a late word counts");
    return YES;
}
static BOOL effects_elsewhere(void)
{
    // Only a DualSense has such triggers: nobody asks another one for them.
    any = FOR_GOOD;
    Pad *a = new_pad(SHOCK), *b = new_pad(XBOX);
    for (int i = 0; i < 2; i++) {
        Pad *p = i ? b : a;
        comes(p);
        NEED(comes_back(p, 1500), why);
        for (int n = 0; n < 5; n++) { NEED(say(PUSH(1), POINT(2, 6, 8)), "refused"); rest(50); }
        goes(p);
        NEED(is_connected(NO, 1500), "the disconnect never showed");
    }
    NEED(!calls[TRIGGER], "asked for a DualSense's triggers");
    Args later = { .op = 5 };
    wm_dualsense_call(&later);
    NEED(!later.ok, "what this bridge does not know is answered");
    return YES;
}
static BOOL dualshock(void) { return another_brand(SHOCK); }
static BOOL xbox(void) { return another_brand(XBOX); }
static BOOL unknown_brand(void) { return another_brand(GENERAL); }
static BOOL parts_missing(void)
{
    // No rumble, no light, no second menu button, no buttons in the sticks: the rest works.
    Args c = { .op = 3, .light_b = 0.25f, .motor_lt = 0.5f, .motor_rt = 0.5f, .flags = 3 };
    wm_dualsense_call(&c);
    any = FOR_GOOD;
    rumbles = 1;
    Pad *a = new_pad(XBOX);
    a->haptics = nil;
    a->light = nil;
    a->in[1] = a->in[12] = a->in[13] = nil;
    comes(a);
    NEED(comes_back(a, 300), why);
    return every_part(a);
}
static BOOL read_now(void)
{
    // Asked for what it says now (WINMAC_INPUT_FRESH) the title does not get what the last tick saw.
    Pad *p = playing();
    for (int i = 0; i < 60; i++) {
        const int down = !(i & 1);
        p->in[2]->v = down;
        Args a = { .flags = (uint32_t)any | 1u << 2 };
        wm_dualsense_call(&a);
        NEED(((a.buttons & 4) != 0) == down, "what it got was old");
        rest(i % 9);
    }
    return comes_back(p, 300);
}
static BOOL another_brand_hangs(void)
{
    // Its rumble is asked for and never answered.
    any = FOR_GOOD;
    hangs_only_when_gone = 0;
    hangs_at = ENGINE_START;
    rumbles = 1;
    Pad *a = new_pad(XBOX), *b = new_pad(SHOCK);
    comes(a);
    NEED(comes_back(a, 300), why);
    NEED(within(1000, ^BOOL { return calls[ENGINE_START] > 0; }), "the rumble was never asked for");
    NEED(comes_back(a, 300), why);
    goes(a);
    rest(300);
    comes(b);
    return comes_back(b, 300);
}
static BOOL dualsense_first(void)
{
    // Whatever came first or last: until somebody uses another one. The sticks are a little off rest and say who is read.
    any = FOR_GOOD;
    Pad *a = new_pad(XBOX), *b = new_pad(OWN), *c = new_pad(SHOCK);
    a->ls->x->v = 0.1f; b->ls->x->v = 0.2f; c->ls->x->v = 0.3f;
    comes(a);
    NEED(is_connected(YES, 300), "the only one is not read");
    comes(b);
    comes(c);
    NEED(within(300, ^BOOL { return left_x == 0.2f; }), "the DualSense does not go first");
    NEED(!within(500, ^BOOL { return left_x != 0.2f; }), "the DualSense does not stay");
    NEED(wm_guide_dualsense(), "active DualSense, missing symbols");
    // The others are used in turn.
    NEED(comes_back(a, 600), why);
    NEED(!wm_guide_dualsense(), "a nearby DualSense took the active Xbox legend");
    NEED(left_x == 0.1f, "the one that is used is not read");
    rest(1200);
    NEED(left_x == 0.1f, "the DualSense takes over from one that is in use");
    NEED(comes_back(c, 600) && left_x == 0.3f, "the third one is not read");
    NEED(!lost, "the title saw a disconnect in between");
    // The one in use goes: the DualSense is next, also when another one came later and was used. (One let go is at rest
    // until it moves.)
    goes(a);
    rest(50);
    comes(a);
    NEED(comes_back(a, 600) && comes_back(c, 600), "they are no longer read in turn");
    goes(c);
    a->ls->x->v = 0.15f; b->ls->x->v = 0.25f;
    NEED(within(300, ^BOOL { return left_x == 0.25f; }), "the DualSense is not next");
    goes(b);
    a->ls->x->v = 0.1f;
    NEED(within(300, ^BOOL { return left_x == 0.1f; }), "the last one is not read");
    NEED(!lost, "the title saw a disconnect with one still there");
    goes(a);
    NEED(is_connected(NO, 1000), "the last disconnect never showed");
    return comes_back((comes(c), c), 300);
}
static BOOL never_at_rest(void)
{
    // A throttle that macOS takes for a gamepad: an axis at its end that trembles, and a switch that is on.
    any = FOR_GOOD;
    Pad *t = new_pad(GENERAL), *a = new_pad(OWN);
    t->category = @"HID";
    __block _Atomic int trembles = 1;
    __block _Atomic float at = -1;
    t->ls->x->v = -1;
    t->in[5]->v = 1;
    dispatch_async(dispatch_get_global_queue(0, 0), ^{
        while (trembles) { rest(5); t->ls->x->v = at; rest(5); t->ls->x->v = at + 0.02f; }
    });
    comes(t);
    NEED(is_connected(YES, 300), "it is not there");
    NEED(!within(1000, ^BOOL { return left_x != 0 || buttons; }), "the title gets what nobody pressed or moved");
    comes(a);
    NEED(comes_back(a, 300), "the DualSense beside it does not work");
    NEED(!within(1000, ^BOOL { return left_x != 0; }), "it takes over from the DualSense");
    // Somebody uses it: it is read. And the DualSense again, while it still trembles.
    t->in[2]->v = 1;
    NEED(within(600, ^BOOL { return left_x < -0.9f && buttons & 4; }), "it is not read when it is used");
    t->in[2]->v = 0;
    rest(300);
    NEED(comes_back(a, 600) && left_x == 0, "the DualSense does not get back");
    // Its lever is pushed and stays there: read as well, but it does not keep the game by trembling.
    rest(300);
    at = 0.6f;
    NEED(within(600, ^BOOL { return left_x > 0.5f; }), "it is not read when its lever is pushed");
    rest(300);
    NEED(comes_back(a, 600) && left_x == 0, "the DualSense does not get back from a lever off its rest");
    NEED(!within(1000, ^BOOL { return left_x != 0; }), "the lever takes over again");
    trembles = 0;
    return YES;
}
static BOOL rests_late(void)
{
    // Connected, it has not said anything yet: all zero. Only then comes where its axis is, and nobody has moved that.
    any = FOR_GOOD;
    Pad *t = new_pad(GENERAL), *a = new_pad(OWN);
    t->category = @"HID";
    comes(t);
    rest(120);
    t->ls->x->v = -1;
    NEED(!within(800, ^BOOL { return left_x != 0; }), "the title gets an axis that nobody moved");
    goes(t);
    NEED(is_connected(NO, 1000), "the disconnect never showed");
    comes(a);
    NEED(comes_back(a, 300), why);
    rest(400);
    t->ls->x->v = 0;
    comes(t);
    rest(120);
    t->ls->x->v = -1;
    NEED(!within(800, ^BOOL { return left_x != 0; }), "it takes over from the DualSense");
    // A button counts at any time.
    goes(t);
    rest(300);
    comes(t);
    return comes_back(t, 300);
}
static BOOL holds_on(int kind)
{
    // Somebody drives, with the stick and the trigger held; the hand trembles a little. The DualSense beside gets a knock.
    any = FOR_GOOD;
    Pad *a = new_pad(kind), *b = new_pad(OWN);
    comes(b);
    comes(a);
    NEED(comes_back(a, 600), why);
    __block _Atomic int held = 1;
    a->rt->v = 1;
    dispatch_async(dispatch_get_global_queue(0, 0), ^{
        while (held) { a->ls->y->v = 0.9f; rest(5); a->ls->y->v = 0.89f; rest(5); }
    });
    rest(1000);
    NEED(latest.right_trigger == 1, "it is not read");
    for (int i = 0; i < 3; i++) {
        b->rs->x->v = 0.5f;
        rest(40);
        b->rs->x->v = 0;
        NEED(!within(300, ^BOOL { return latest.right_trigger != 1; }), "a knock at the other one takes the game away");
    }
    // Let go, it no longer keeps the game.
    held = 0;
    rest(50);
    a->rt->v = a->ls->y->v = 0;
    rest(400);
    return comes_back(b, 600);
}
// The connection of the only controller breaks off for a moment while somebody holds the trigger. Its first word comes a
// little after it is back, and the trigger is there again at once.
static BOOL back_held(int kind)
{
    any = FOR_GOOD;
    Pad *a = new_pad(kind);
    comes(a);
    NEED(comes_back(a, 600), why);
    for (int away = 150; away <= 1000; away += 850) {
        a->rt->v = 1;
        NEED(within(300, ^BOOL { return latest.right_trigger == 1; }), "it is not read");
        goes(a);
        rest(away);
        a->rt->v = 0;
        comes(a);
        rest(60);
        a->rt->v = 1;
        NEED(within(200, ^BOOL { return latest.right_trigger == 1; }), "the trigger that is held is not there any more");
        a->rt->v = 0;
        NEED(within(300, ^BOOL { return latest.right_trigger == 0; }), "let go, it is still down");
    }
    return YES;
}
static BOOL dualshock_back_held(void) { return back_held(SHOCK); }
static BOOL xbox_back_held(void) { return back_held(XBOX); }
static BOOL dualshock_holds_on(void) { return holds_on(SHOCK); }
static BOOL xbox_holds_on(void) { return holds_on(XBOX); }
static BOOL unused_beside(void)
{
    // The one in use goes, and another one is there that nobody has used. With a DualSense alone allowed a second one takes
    // over at once, as it always did.
    Pad *a = playing(), *b = new_pad(OWN), *c = new_pad(OWN), *more[] = { new_pad(SHOCK), new_pad(XBOX), new_pad(GENERAL), b };
    more[2]->category = @"HID";
    comes(b);
    rest(3200);
    goes(a);
    NEED(!is_connected(NO, 1000), "the second DualSense does not take over");
    // Every controller allowed: the title is told, and that lasts until somebody uses one.
    any = FOR_GOOD;
    for (int i = 0; i < 3; i++) comes(more[i]);
    comes(a);
    NEED(comes_back(a, 600), why);
    rest(3200);
    goes(a);
    NEED(is_connected(NO, 1000), "the title is not told");
    NEED(!is_connected(YES, 1500), "one that nobody uses takes over");
    // The first one is back, and nobody has pressed anything yet.
    comes(a);
    NEED(is_connected(YES, 300), "the first one is back, and the title is not told");
    NEED(comes_back(a, 300), why);
    // The cable: a new object comes, the old one goes, and nobody else takes its place.
    lost = 0;
    comes(c);
    rest(100);
    goes(a);
    NEED(!is_connected(NO, 1000), "the title is told although the same controller is there by its cable");
    NEED(comes_back(c, 300), why);
    // Each of the others is used in turn and goes.
    goes(c);
    for (int i = 0; i < 4; i++) {
        NEED(is_connected(NO, 1000), "the title is not told the next time");
        NEED(comes_back(more[i], 300), why);
        goes(more[i]);
    }
    return is_connected(NO, 1000);
}
static BOOL nobody_asks_for_good(void)
{
    // The title asks for nothing for 3 s, as while it loads: the controller stays the title's.
    any = FOR_GOOD;
    Pad *a = new_pad(XBOX);
    comes(a);
    NEED(comes_back(a, 300), why);
    away = 1;
    rest(3000);
    int before = profiles;
    rest(200);
    NEED(profiles - before > 5, "it is no longer read");
    away = 0;
    NEED(comes_back(a, 100), why);
    NEED(!lost, "the title saw a disconnect");
    return YES;
}
static BOOL released_again(void)
{
    // Ten times away and back: what belonged to the old ones is given back, and rumble and light work with the last.
    Args c = { .op = 3, .light_b = 0.25f, .flags = 1 };
    wm_dualsense_call(&c);
    Pad *p[10];
    for (int i = 0; i < 10; i++) {
        p[i] = new_pad(OWN);
        shakes = lit = 0;
        rumbles = 1;
        comes(p[i]);
        NEED(comes_back(p[i], 300), why);
        NEED(within(1000, ^BOOL { return shakes > 0; }), "no rumble after a reconnect");
        NEED(within(1000, ^BOOL { return lit > 0; }), "no light after a reconnect");
        goes(p[i]);
        NEED(is_connected(NO, 1000), "the disconnect never showed");
    }
    NEED(within(1500, ^BOOL { return engines_running == 0; }), "engines of old controllers still run");
    for (int i = 0; i < 10; i++) {
        Pad *q = p[i];
        NEED(within(1500, ^BOOL { return [q->controller retainCount] == 1; }), "an old controller is still held");
    }
    return YES;
}
static BOOL haptic_server_anew(void)
{
    // "The client must release all haptic pattern players and recreate them" (CHHapticEngine.h, resetHandler).
    Pad *a = playing();
    server++;
    @synchronized (engines) {
        for (NSValue *v in engines) {
            Engine *e = [[v.nonretainedObjectValue retain] autorelease];
            if (e.resetHandler) e.resetHandler();
        }
    }
    rest(50);
    shakes = 0;
    NEED(within(2500, ^BOOL { return shakes > 0; }), "no rumble any more");
    return comes_back(a, 300);
}
static BOOL loops_refused(void)
{
    // The next try came a second later and was refused as well: no title had any rumble (seen on macOS 27.2.1).
    no_loops = 1;
    double from = ms();
    Pad *a = playing(), *b = new_pad(OWN);
    NEED(shakes > 0 && felt() == 2, "no rumble");
    NEED(ms() - from < 600, "it takes too long");
    goes(a);
    rest(300);
    shakes = 0;
    comes(b);
    NEED(comes_back(b, 300), why);
    NEED(within(600, ^BOOL { return shakes > 0 && felt() == 2; }), "no rumble with the next one");
    rest(1200);
    NEED(refused == 1, "it asks again for what was refused");
    NEED(felt() == 2, "it did not last");
    return YES;
}
static BOOL rumble_goes_on(void)
{
    // Said once and then no more. A player that does not loop ends with its event, and the rumble may not.
    no_loops = 1;
    playing();
    rumbles = 0;
    rest(60);
    Args r = { .op = 1, .motor_low = 0.5f, .motor_high = 0.5f };
    wm_dualsense_call(&r);
    NEED(within(300, ^BOOL { return felt() == 2; }), "no rumble");
    double last = ms(), silent = 0;
    for (double end = last + 3.5 * DS_EVENT; ms() < end; rest(2)) {
        if (felt() == 2) last = ms();
        else if (ms() - last > silent) silent = ms() - last;
    }
    NEED(silent < 40, "it stops in between");
    r.motor_low = r.motor_high = 0;
    wm_dualsense_call(&r);
    NEED(within(300, ^BOOL { return !felt(); }), "it does not stop");
    rest(1.5 * DS_EVENT);
    NEED(!felt(), "it comes back");
    return YES;
}
static BOOL cable_plugged_in(void)
{
    // Bluetooth goes, USB comes 150 ms later: for the title it never left.
    Pad *a = playing(), *b = new_pad(OWN);
    a->ls->x->v = 1;
    rest(50);
    goes(a);
    rest(60);
    NEED(left_x == 0, "the stick is still held while nothing is there");
    rest(90);
    comes(b);
    NEED(comes_back(b, 300), why);
    NEED(!lost, "the title saw a disconnect");
    return YES;
}
static BOOL notifications_late(void)
{
    Pad *a = playing(), *b = new_pad(OWN);
    dispatch_async(framework, ^{ rest(3000); });
    rest(50);
    goes(a);
    rest(300);
    comes(b);
    return comes_back(b, 1500);
}
static BOOL hung_eighty_times(void)
{
    // Every connection leaves a request behind that never returns.
    Pad *a = playing();
    hangs_at = ENGINE_STOP;
    for (int i = 0; i < 80; i++) {
        goes(a);
        rest(20);
        a = new_pad(OWN);
        comes(a);
        NEED(comes_back(a, 300), why);
    }
    return YES;
}
static BOOL input_queue_asks_nothing(void)
{
    // Whatever the system is asked for, it is not asked on the queue that reads the input.
    Args c = { .op = 3, .light_b = 0.25f, .flags = 1 };
    wm_dualsense_call(&c);
    Pad *a = playing(), *b = new_pad(OWN);
    goes(a);
    rest(300);
    comes(b);
    NEED(comes_back(b, 300), why);
    rest(300);
    for (int place = PLAYER_STOP; place < PLACES; place++) NEED(calls[place], "not everything was asked for");
    NEED(!calls_on_input, "the system is asked on the queue of the input");
    return YES;
}

// Random order, delays, missing notifications, dead ones that stay listed, late profiles, lost focus, requests that hang.
static unsigned seed;
static unsigned dice(unsigned n) { seed = seed * 1103515245u + 12345u; return (seed >> 16) % n; }
static void later(double t, dispatch_block_t what)
{
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(t * NSEC_PER_MSEC)), dispatch_get_global_queue(0, 0), what);
}
static BOOL random_order(void)
{
    static char text[200];
    double worst = 0;
    Pad *a = playing();
    int rounds = getenv("ROUNDS") ? atoi(getenv("ROUNDS")) : 12;
    for (int round = 0; round < rounds; round++) {
        unsigned was = seed;
        hangs_at = dice(3) ? (int)dice(PLACES) : 0;
        if (hangs_at == LIST) hangs_at = 0;
        BOOL same = dice(10) < 3, went_said = dice(10) > 0, came_said = dice(10) > 1, stays = !same && !dice(6);
        BOOL focus_goes = !dice(3), focus_said = dice(4) > 0;
        int kind = dice(5) ? OWN : (int)dice(2);
        a->ls->x->v = 1;                    // the last thing it says: the stick is held
        rest(30);
        Pad *b = same ? a : new_pad(OWN), *old = a;
        a->gone = 1;
        double off = dice(300), on = dice(300), said_off = dice(400), said_on = dice(400), profile = dice(500);
        if (!same && !stays) later(off, ^{ listed(old, NO); });
        if (same) { listed(a, NO); on += 5; }
        if (went_said) later(said_off, ^{ say_went(old); });
        if (focus_goes) { focus(NO, YES); later(dice(500), ^{ focus(YES, focus_said); }); }
        rest(dice(60));
        if (same) { a->gone = 0; a->ls->x->v = 0; }
        b->kind = kind;
        if (kind != OWN) { b->category = @"HID"; later(profile, ^{ b->category = @"DualSense"; b->kind = OWN; }); }
        later(on, ^{ listed(b, YES); });
        if (came_said) later(said_on, ^{ say_came(b); });
        double t = press(b, LONG);
        rest(100 + dice(600));              // what is still on its way arrives, and must not cost the new one its input
        double again = t < 0 ? -1 : press(b, LONG);
        snprintf(text, sizeof text, "round %d (%s object, profile %d, request %d hangs) began with SEED=%u: "
                 "%.0f ms, then %.0f ms%s", round, same ? "same" : "new", kind, (int)hangs_at, was, t, again,
                 left_x != 0 ? ", the old stick is held" : "");
        why = text;
        if (t > worst) worst = t;
        answer = worst;
        if (t < 0 || again < 0 || left_x != 0) return NO;
        a = b;
    }
    return worst < 2500;
}
static BOOL end_with_hung_haptics(void)
{
    playing();
    hangs_only_when_gone = 0;
    hangs_at = ENGINE_STOP;
    polling = 0;
    rest(50);
    __block _Atomic int back = 0;
    double from = ms();
    dispatch_async(dispatch_get_global_queue(0, 0), ^{ Args a = { .op = 2 }; wm_dualsense_call(&a); back = 1; });
    NEED(within(LONG, ^BOOL { return back; }), "the shutdown does not return within 4 s");
    answer = ms() - from;
    return YES;
}
// What macOS says when a stick and the D-pad are on one element: the larger value (seen on 27.2.1).
static void on_one(Input *e, float x, float y, int dpad)
{
    float v[4] = { y > 0 ? y : 0, y < 0 ? -y : 0, x < 0 ? -x : 0, x > 0 ? x : 0 };
    Input *to[4] = { e->up, e->down, e->left, e->right };
    for (int i = 0; i < 4; i++) to[i]->v = dpad >> i & 1 ? 1 : v[i];
    e->x->v = to[3]->v - to[2]->v;
    e->y->v = to[0]->v - to[1]->v;
}
enum { UP = 1, DOWN = 2, LEFT = 4, RIGHT = 8 };
// Whether the title gets this from now on: the left stick, the right one and the D-pad.
static BOOL has(float lx, float ly, float rx, float ry, int dpad)
{
    return within(300, ^BOOL {
        Args a = latest;
        return fabsf(a.left_x - lx) < 0.001f && fabsf(a.left_y - ly) < 0.001f && fabsf(a.right_x - rx) < 0.001f &&
               fabsf(a.right_y - ry) < 0.001f && (a.buttons >> 6 & 15) == (uint64_t)dpad;
    });
}
static BOOL stick_on_dpad(void)
{
    Pad *p = playing();
    p->lands = [@{ GCInputLeftThumbstick : GCInputDirectionPad } retain];
    on_one(p->dpad, 0, 0, 0);
    p->ls->x->v = 0.3f;         // where it was when somebody changed the setting: it says that for good
    NEED(has(0, 0, 0, 0, 0), "the stick is not at rest");
    on_one(p->dpad, 0.3f, -0.15f, 0);
    NEED(has(0.3f, -0.15f, 0, 0, 0), "a stick that goes a little way is not the stick");
    on_one(p->dpad, 1, 0, 0);
    NEED(has(1, 0, 0, 0, 0), "a stick that has got to its end is the D-pad");
    rest(100);
    NEED(has(1, 0, 0, 0, 0), "a stick that is held at its end is the D-pad");
    on_one(p->dpad, -1, 0, 0);
    NEED(has(-1, 0, 0, 0, 0), "a stick from one end to the other is the D-pad");
    on_one(p->dpad, 0.02f, 0.01f, 0);
    NEED(has(0.02f, 0.01f, 0, 0, 0), "a stick that rests a little beside the middle does not say so");
    on_one(p->dpad, 0.02f, 0.01f, RIGHT);
    NEED(has(0, 0, 0, 0, RIGHT), "the D-pad is not the D-pad");
    on_one(p->dpad, 0.02f, 0.01f, UP | RIGHT);
    NEED(has(0, 0, 0, 0, UP | RIGHT), "two sides of the D-pad");
    on_one(p->dpad, 0.02f, 0.01f, UP);
    NEED(has(0, 0, 0, 0, UP), "from one side of the D-pad to the next");
    on_one(p->dpad, 0.4f, 0, UP);
    NEED(has(0.4f, 1, 0, 0, 0), "the thumb has gone on to the stick");
    on_one(p->dpad, 0, 0, 0);
    NEED(has(0, 0, 0, 0, 0), "let go");

    // They have changed places: each is alone, and nothing has to be told apart.
    p->lands = [@{ GCInputLeftThumbstick : GCInputDirectionPad, GCInputDirectionPad : GCInputLeftThumbstick } retain];
    on_one(p->ls, 0, 0, 0);
    on_one(p->dpad, 0, 1, 0);
    NEED(has(0, 1, 0, 0, 0), "changed places: the stick, at its end at once");
    on_one(p->ls, 0, 0, DOWN | LEFT);
    NEED(has(0, 1, 0, 0, DOWN | LEFT), "changed places: both at once");
    on_one(p->dpad, 0, 0, 0);
    NEED(has(0, 0, 0, 0, DOWN | LEFT), "changed places: the D-pad alone");
    on_one(p->ls, 0, 0, 0);

    // The stick of the camera, and the left one as it is.
    p->lands = [@{ GCInputRightThumbstick : GCInputDirectionPad } retain];
    p->ls->x->v = -0.5f;
    on_one(p->dpad, 0.6f, 0.2f, 0);
    NEED(has(-0.5f, 0, 0.6f, 0.2f, 0), "the right stick");
    on_one(p->dpad, 0, 0, 0);
    NEED(has(-0.5f, 0, 0, 0, 0), "the right stick, let go");
    on_one(p->dpad, 0, 0, LEFT);
    NEED(has(-0.5f, 0, 0, 0, LEFT), "the D-pad beside the right stick");

    // Other settings of macOS stay what they are, and so does the D-pad without any.
    p->lands = [@{ GCInputLeftThumbstick : GCInputRightThumbstick, GCInputButtonA : GCInputButtonB } retain];
    on_one(p->dpad, 0, 0, DOWN);
    p->rs->y->v = 0.7f;
    NEED(has(-0.5f, 0, 0, 0.7f, DOWN), "sticks that have changed places in macOS");
    p->lands = nil;
    NEED(has(-0.5f, 0, 0, 0.7f, DOWN), "no settings in macOS");
    return YES;
}
// macOS says that a stick is the D-pad, and it is not: nothing here may turn that round.
static BOOL stick_only_said(void)
{
    Pad *p = playing();
    for (int swapped = 0; swapped < 2; swapped++) {
        p->lands = nil;
        on_one(p->ls, 0, 0, 0);
        on_one(p->dpad, 0, 0, 0);
        NEED(has(0, 0, 0, 0, 0), "at rest");
        p->lands = [(swapped ? @{ GCInputLeftThumbstick : GCInputDirectionPad, GCInputDirectionPad : GCInputLeftThumbstick }
                             : @{ GCInputLeftThumbstick : GCInputDirectionPad }) retain];
        rest(50);
        for (int i = 1; i < 7; i++) {               // the thumb goes to the end, as fast as a hand does
            on_one(p->ls, i / 7.f, i / 14.f, 0);
            rest(16);
        }
        on_one(p->ls, 1, 0.5f, 0);
        NEED(has(1, 0.5f, 0, 0, 0), swapped ? "changed places, only said: the stick" : "only said: the stick");
        on_one(p->dpad, 0, 0, LEFT);
        NEED(has(1, 0.5f, 0, 0, LEFT), swapped ? "changed places, only said: the D-pad" : "only said: the D-pad");
        on_one(p->ls, 0, 0, 0);
        NEED(has(0, 0, 0, 0, LEFT), "only said: let go");
        on_one(p->dpad, 0, 0, 0);
    }
    // They have really changed places, and the D-pad goes on for long: it never looks like a stick.
    p->lands = nil;
    NEED(has(0, 0, 0, 0, 0), "at rest again");
    p->lands = [@{ GCInputLeftThumbstick : GCInputDirectionPad, GCInputDirectionPad : GCInputLeftThumbstick } retain];
    for (int i = 0; i < 24; i++) {
        const int side = 1 << (i & 3);
        on_one(p->ls, 0, 0, side);
        if (i % 3 == 0) {                           // a corner, on the circle
            on_one(p->ls, i & 1 ? 0.7071f : -0.7071f, 0.7071f, 0);
            NEED(has(0, 0, 0, 0, UP | (i & 1 ? RIGHT : LEFT)), "a corner of the D-pad");
        } else {
            NEED(has(0, 0, 0, 0, side), "a side of the D-pad");
        }
    }
    on_one(p->ls, 0, 0, 0);
    on_one(p->dpad, 0.4f, 0.3f, 0);
    NEED(has(0.4f, 0.3f, 0, 0, 0), "and the stick is still the stick");
    return YES;
}
static BOOL stick_on_dpad_wanted(void)
{
    setenv("WINMAC_PAD_STICKS", "0", 1);
    Pad *p = playing();
    p->lands = [@{ GCInputLeftThumbstick : GCInputDirectionPad } retain];
    on_one(p->dpad, 0.3f, 0.4f, 0);
    NEED(has(0, 0, 0, 0, UP | RIGHT), "it is not what macOS makes of it");
    return YES;
}

static BOOL end(void)
{
    playing();
    polling = 0;
    rest(50);
    Args a = { .op = 2 };
    double from = ms();
    wm_dualsense_call(&a);
    answer = ms() - from;
    NEED(within(500, ^BOOL { return engines_running == 0; }), "the rumble goes on after the shutdown");
    Args b = {0};
    wm_dualsense_call(&b);
    NEED(!b.ok && !b.connected, "a late call is answered");
    return answer < 500;
}

#define CASE(name, text) { #name, name, text, NO },
#define FROM_OFF(name, text) { #name, name, text, YES },        // about the time before every controller is allowed
static const struct { const char *name; BOOL (*run)(void); const char *text; BOOL from_off; } CASES[] = {
    CASE(same_object, "away and back as the same object")
    CASE(new_object, "away and back as a new object")
    CASE(connect_first, "the new one's connect before the old one's disconnect")
    CASE(connect_first_list_late, "the same, and the list names the new one 200 ms later")
    CASE(connect_first_same_object, "connect before disconnect, both of the same object")
    CASE(connect_first_same_object_list_late, "the same, and the list names it again 150 ms later")
    CASE(disconnect_unsaid, "no disconnect notification")
    CASE(connect_unsaid, "no connect notification")
    CASE(old_one_stays_listed, "the list still names the old one when the new one comes")
    CASE(old_one_never_leaves, "nobody says that the old one went")
    CASE(gone_but_listed, "its disconnect came, the list names it all the same")
    CASE(list_always_empty, "the list stays empty, the notifications come")
    CASE(general_first, "a controller of no kind first, a DualSense 0.5 s later")
    CASE(general_for_good, "called a DualSense, but only with the general profile")
    CASE(without_profile_first, "no profile first, a DualSense 0.5 s later")
    CASE(profile_away_for_a_moment, "the profile is away for 100 ms while connected")
    CASE(focus_away_and_back, "the focus is away during the reconnect, and comes back")
    CASE(focus_back_unsaid, "the same, and nobody says that it is back")
    CASE(framework_takes_us_for_background, "the framework takes the app for one in the background")
    CASE(hung_player_stop, "stopping the old one's player never returns")
    CASE(hung_engine_stop, "stopping the old one's engine never returns")
    CASE(hung_trigger_off, "turning the old one's triggers off never returns")
    CASE(hung_engine_start, "starting the engine of one that just went never returns")
    CASE(hung_list, "asking for the list never returns")
    CASE(hung_new_engine, "making the new one's engine never returns")
    CASE(hung_new_player, "making the new one's player never returns")
    CASE(hung_new_trigger, "setting the new one's triggers never returns")
    CASE(hung_new_light, "setting the new one's light never returns")
    CASE(haptics_throw, "the haptics raise an exception")
    CASE(slow_haptics, "every haptic request takes 60 ms")
    CASE(two_controllers, "two DualSense, used in turn")
    CASE(effects, "what the triggers do, said again and again, and no longer")
    CASE(effects_answered, "whether the controller does what its triggers are told")
    CASE(light_told, "the log says once which light it has")
    CASE(effects_end, "the triggers in the background, with the next one and at the end")
    FROM_OFF(another_kind_too, "a pad of another kind beside it")
    FROM_OFF(another_kind_will_do, "a pad of another kind, and any will do")
    FROM_OFF(nobody_asks, "any will do, and nobody asks for 3 s")
    FROM_OFF(dualshock, "a DualShock 4, once every controller will do")
    FROM_OFF(xbox, "the same with an Xbox controller")
    FROM_OFF(unknown_brand, "the same with one of no known kind")
    FROM_OFF(kinds, "what each one is")
    FROM_OFF(more_buttons, "Share, the paddles and the touchpad by themselves")
    FROM_OFF(told_dualsense, "colour and hard triggers while it is there, and for the next one")
    FROM_OFF(told_dualshock, "the same with a DualShock 4, which has the light alone")
    FROM_OFF(effects_elsewhere, "effects for the triggers of a DualShock 4 and an Xbox controller")
    CASE(parts_missing, "a controller without rumble, light, View and stick buttons")
    CASE(read_now, "asked for what the controller says now")
    CASE(another_brand_hangs, "the rumble of an Xbox controller is never answered")
    CASE(dualsense_first, "Xbox, DualSense and DualShock 4 at once")
    CASE(never_at_rest, "a throttle that trembles at its end beside a DualSense")
    CASE(rests_late, "a throttle that says only after 120 ms where its axis is")
    CASE(dualshock_holds_on, "a DualShock 4 is held, the DualSense beside it gets a knock")
    CASE(xbox_holds_on, "the same with an Xbox controller")
    CASE(dualshock_back_held, "a DualShock 4 is away for a moment with its trigger held")
    CASE(xbox_back_held, "the same with an Xbox controller")
    FROM_OFF(unused_beside, "the one in use goes, and nobody has used the others")
    CASE(nobody_asks_for_good, "every controller will do, and nobody asks for 3 s")
    CASE(released_again, "ten times away and back")
    CASE(cable_plugged_in, "Bluetooth goes, USB comes 150 ms later")
    CASE(notifications_late, "both notifications come 3 s late")
    CASE(hung_eighty_times, "80 reconnects, each leaves a request that never returns")
    CASE(haptic_server_anew, "the system's haptic server begins anew")
    CASE(loops_refused, "macOS refuses a player that loops")
    CASE(rumble_goes_on, "and with the simple one a rumble goes on for as long as it is wanted")
    CASE(input_queue_asks_nothing, "no request on the queue of the input")
    CASE(random_order, "reconnects in random order (SEED, ROUNDS)")
    CASE(stick_on_dpad, "macOS makes a stick the D-pad, and here it stays a stick")
    CASE(stick_on_dpad_wanted, "the same, and somebody wants it so")
    CASE(stick_only_said, "macOS says so and does not do it")
    CASE(end, "shutdown")
    CASE(end_with_hung_haptics, "shutdown while the haptics never answer")
};

int main(int n, char **v)
{
    setvbuf(stdout, NULL, _IOLBF, 0);
    seed = getenv("SEED") ? (unsigned)atoi(getenv("SEED")) : 1;
    const int count = sizeof CASES / sizeof *CASES;
    if (n == 2 && !strcmp(v[1], "--names")) {
        for (int i = 0; i < count; i++) printf(CASES[i].from_off ? "%1$s\n" : "%1$s\n%1$s+any\n", CASES[i].name);
        return 0;
    }
    char *plus = n == 2 ? strstr(v[1], "+any") : NULL;
    if (plus) { *plus = 0; any = FOR_GOOD; }
    list = [NSMutableArray new];
    engines = [NSMutableArray new];
    players = [NSMutableArray new];
    framework = dispatch_queue_create("stand-in framework", NULL);
    Class c = [GCController class];
    replace(c, @selector(controllers), (IMP)stand_in_controllers);
    replace(c, @selector(shouldMonitorBackgroundEvents), (IMP)stand_in_background);
    replace(c, @selector(setShouldMonitorBackgroundEvents:), (IMP)stand_in_set_background);
    NSApp = (id)[App new];
    alarm(120);         // a case that never comes back ends
    for (int i = 0; i < count; i++) {
        if (n != 2 || strcmp(v[1], CASES[i].name)) continue;
        dispatch_async(dispatch_get_global_queue(0, 0), ^{
            pthread_t t;
            pthread_create(&t, NULL, poll_thread, NULL);
            within(1000, ^BOOL { return polls > 3; });
            BOOL good;
            @autoreleasepool { good = CASES[i].run(); }
            printf("%s|%s%s|%s|%.0f|%s\n", good ? "ok" : "FAIL", CASES[i].name, plus ? "+any" : "", CASES[i].text, answer, good ? "" : why);
            _exit(!good);
        });
        dispatch_main();
    }
    fprintf(stderr, "no such case\n");
    return 2;
}
OBJC

flags=(-g -mmacosx-version-min=15.0 -Wall -Wextra -Werror -DDS_EVENT=1000)
clang $flags -O2 -fobjc-arc -include "$tmp/names.h" -c "$source" -o "$tmp/dualsense.o"
clang $flags -O1 -Wno-unused-parameter -Wno-objc-method-access -c "$tmp/cases.m" -o "$tmp/cases.o"
clang "$tmp/dualsense.o" "$tmp/cases.o" -framework AppKit -framework GameController -framework CoreHaptics -o "$tmp/cases"

# Each in a process of its own: dualsense.m starts and ends once.
cases=("$@")
[ $# -gt 0 ] || cases=(${(f)"$("$tmp/cases" --names)"})
print -l $cases | xargs -P 4 -I{} sh -c '
    "$1/cases" "$2" 2> "$1/$2.err"; code=$?
    [ $code -le 1 ] || echo "FAIL|$2||-1|it ended with $code: $(tail -n 1 "$1/$2.err")"' _ "$tmp" {} |
awk -F'|' '
    $1 == "ok" { good++; next }
    { bad++; printf "FAIL %s (%s): %s\n", $2, $3, $5 }
    END { printf "DualSense: %d cases passed, %d failed\n", good, bad; exit bad > 0 || !good }'
