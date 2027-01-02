#!/bin/sh
# Check what the Metal bridge's mouse monitor makes of events. The events are made in memory and handed to its handler:
# none is sent to the system, no window opens, and the pointer is left alone.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-mouse.XXXXXX")"
trap 'rm -f "$tmp/check.m" "$tmp/check" "$tmp/said"; rmdir "$tmp"' EXIT

{
    cat <<'OBJC'
#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#include <assert.h>
#include <libproc.h>
#include <math.h>
#include <os/lock.h>
typedef uint32_t NTSTATUS;
typedef uint64_t u64;
#define WM_X86_ORDER
static void *metal_view;
// The processes that make events here have made-up numbers and names, and so has the controller that is read.
static int pad_there, names_asked;
int wm_pad_read(void) { return pad_there; }
static int name_of(int pid, void *name, uint32_t size)
{
    ++names_asked;
    return strlcpy(name, pid == 41 ? "steam_osx" : pid == 42 ? "Steam Helper" : pid == 43 ? "keyboard app" : "", size);
}
#define proc_name name_of
static void archive_install_window_close_observer(NSWindow *w) { (void)w; }
// The pointer stays with whoever is at the Mac.
static int pointer_free = 1, cursor_hidden;
#define CGAssociateMouseAndMouseCursorPosition(on) (pointer_free = (on))
@interface TestCursor : NSObject
@end
@implementation TestCursor
+ (void)hide { cursor_hidden = 1; }
+ (void)unhide { cursor_hidden = 0; }
+ (void)setHiddenUntilMouseMoves:(BOOL)flag { cursor_hidden = flag; }
@end
#define NSCursor TestCursor
@interface TestApp : NSObject
@property(getter=isActive) BOOL active;
@property NSMenu *mainMenu;
@property id delegate;
@end
@implementation TestApp
@end
static TestApp *app;
#define NSApp app
OBJC
    # The Objective-C source is embedded in the bridge's build script.
    sed -n '/^static os_unfair_lock mouse_lock/,/^\/\/ 2: a Metal layer/p; /^struct poll_mouse_args/,/^}/p' "$root/tools/macos/metal-bridge.sh"
    cat <<'OBJC'
static NSEvent *(^monitor)(NSEvent *);
static NSEventMask asked_for;
static id take(id self, SEL cmd, NSEventMask mask, NSEvent *(^handler)(NSEvent *))
{
    (void)self; (void)cmd;
    asked_for = mask;
    monitor = [handler copy];
    return nil;
}

static void give(CGEventRef e)
{
    monitor([NSEvent eventWithCGEvent:e]);
    CFRelease(e);
}

static BOOL lets_through(CGEventRef e, int64_t maker)
{
    CGEventSetIntegerValueField(e, kCGEventSourceUnixProcessID, maker);
    NSEvent *event = [NSEvent eventWithCGEvent:e];
    // What the monitor did not ask for goes by it.
    BOOL through = !(asked_for & NSEventMaskFromType(event.type)) || monitor(event) != nil;
    CFRelease(e);
    return through;
}

static struct poll_mouse_args polled(void)
{
    struct poll_mouse_args a;
    poll_mouse(&a);
    return a;
}

// The wheel's notches after one event: `natural` as with "Natural scrolling", `phase` 1 where a swipe begins.
static double wheel(int step, int precise, int natural, int phase, int rolls_on, CGEventFlags flags)
{
    CGEventRef e = CGEventCreateScrollWheelEvent2(NULL, precise ? kCGScrollEventUnitPixel : kCGScrollEventUnitLine, 1, step, 0, 0);
    CGEventSetIntegerValueField(e, 137, natural); // isDirectionInvertedFromDevice
    CGEventSetIntegerValueField(e, kCGScrollWheelEventScrollPhase, phase);
    CGEventSetIntegerValueField(e, kCGScrollWheelEventMomentumPhase, rolls_on);
    CGEventSetFlags(e, flags);
    give(e);
    return polled().scroll_y;
}

static u64 button(CGEventType type, CGMouseButton number)
{
    give(CGEventCreateMouseEvent(NULL, type, CGPointMake(5, 5), number));
    return polled().buttons;
}

static void key(CGKeyCode code, int repeat)
{
    CGEventRef e = CGEventCreateKeyboardEvent(NULL, code, true);
    CGEventSetIntegerValueField(e, kCGKeyboardEventAutorepeat, repeat);
    give(e);
}

// Wine's window: what it was last told of the keys Shift, Control and Command.
@interface TestWindow : NSObject
@property NSEventModifierFlags flags;
@property(getter=isKeyWindow) BOOL key;
@property(readonly) NSInteger windowNumber;
@property NSView *contentView;
@property NSPoint mouseLocationOutsideOfEventStream;
@end
@implementation TestWindow
- (void)flagsChanged:(NSEvent *)event { self.flags = event.modifierFlags; }
@end

// Wine's application controller: the event it gives the window again with the focus.
@interface TestController : NSObject
@property(copy) NSEvent *lastFlagsChanged;
@end
@implementation TestController
@end

static NSUInteger buttons_down;
static NSUInteger pressed(id self, SEL cmd)
{
    (void)self; (void)cmd;
    return buttons_down;
}

static u64 captured_after(NSNotificationName name)
{
    [NSNotificationCenter.defaultCenter postNotificationName:name object:nil];
    return polled().captured;
}

static int questions, yes = 1, no;
static int asked_yes(int64_t pid) { (void)pid; ++questions; return yes; }
static int asked_no(int64_t pid) { (void)pid; ++questions; return no; }
static int pad_yes(void) { ++questions; return yes; }
static int pad_no(void) { ++questions; return no; }

// What Steam makes of a controller that is read here does not count, and everything else does.
static void steam(void)
{
    assert(named_steam("steam_osx") && named_steam("Steam Helper") && named_steam("steamwebhelper"));
    assert(!named_steam("") && !named_steam("stea") && !named_steam("mysteam") && !named_steam("check"));
    // Nobody is asked about a real event.
    assert(!pad_echo(1, 0, asked_yes, pad_yes) && !pad_echo(0, 41, asked_yes, pad_yes) && !questions);
    assert(pad_echo(1, 41, asked_yes, pad_yes) && !pad_echo(1, 41, asked_no, pad_yes) && !pad_echo(1, 41, asked_yes, pad_no));

    const int on = !env_off("WINMAC_PAD_ECHO");
    set_mouse_captured_main(1);
    [(TestWindow *)(id)mouse_window setKey:YES];
    polled();
    names_asked = 0;
    for (int64_t maker = 40; maker < 45; maker++) {
        for (pad_there = 0; pad_there < 2; pad_there++) {
            for (int again = 0; again < 3; again++) {
                const BOOL counts = !(on && pad_there && (maker == 41 || maker == 42));
                const u64 before = pad_echoes;
                CGEventRef move = CGEventCreateMouseEvent(NULL, kCGEventMouseMoved, CGPointMake(5, 5), 0);
                CGEventSetIntegerValueField(move, kCGMouseEventDeltaX, 7);
                // Wine may still move its own pointer, but a key does not get to it.
                assert(lets_through(move, maker) && polled().dx == (counts ? 7 : 0));
                assert(lets_through(CGEventCreateKeyboardEvent(NULL, 126, true), maker) == counts);
                assert(lets_through(CGEventCreateMouseEvent(NULL, kCGEventRightMouseDown, CGPointMake(5, 5), 1), maker));
                assert(polled().buttons == (counts ? 2 : 0));
                assert(lets_through(CGEventCreateScrollWheelEvent2(NULL, kCGScrollEventUnitLine, 1, 1, 0, 0), maker));
                assert((polled().scroll_y != 0) == counts);
                // Shift, Control, Option and Command, left and right, are keys too.
                for (CGKeyCode code = 54; code <= 62; code++) {
                    if (code == 57) continue; // Caps Lock
                    assert(lets_through(CGEventCreateKeyboardEvent(NULL, code, true), maker) == counts);
                    assert(lets_through(CGEventCreateKeyboardEvent(NULL, code, false), maker));
                }
                // Let go is let go, also of what counted before the controller was there.
                give(CGEventCreateMouseEvent(NULL, kCGEventRightMouseDown, CGPointMake(5, 5), 1));
                assert(lets_through(CGEventCreateMouseEvent(NULL, kCGEventRightMouseUp, CGPointMake(5, 5), 1), maker));
                assert(polled().buttons == 2 && polled().buttons == 0);
                assert(pad_echoes - before == (counts ? 0 : 12));
            }
        }
    }
    // Each process once, and a real event never.
    assert(names_asked == (on ? 5 : 0));
    pad_there = 1;
    CGEventRef real = CGEventCreateMouseEvent(NULL, kCGEventMouseMoved, CGPointMake(5, 5), 0);
    CGEventSetIntegerValueField(real, kCGMouseEventDeltaY, 3);
    assert(lets_through(real, 0) && polled().dy == 3 && lets_through(CGEventCreateKeyboardEvent(NULL, 126, true), 0));
    assert(lets_through(CGEventCreateKeyboardEvent(NULL, 59, true), 0) && lets_through(CGEventCreateKeyboardEvent(NULL, 59, false), 0));
    assert(names_asked == (on ? 5 : 0));
    // F8 of Steam's making leaves the pointer where it is.
    assert(lets_through(CGEventCreateKeyboardEvent(NULL, 100, true), 41) != on && polled().captured == (u64)on);
    // More of them than are kept in mind are still told apart.
    for (int64_t maker = 100; maker < 120; maker++) assert(lets_through(CGEventCreateKeyboardEvent(NULL, 126, true), maker));
    assert(lets_through(CGEventCreateKeyboardEvent(NULL, 126, true), 41) != on);
}

int main(void)
{
    @autoreleasepool {
        method_setImplementation(class_getClassMethod(NSEvent.class, @selector(addLocalMonitorForEventsMatchingMask:handler:)), (IMP)take);
        method_setImplementation(class_getClassMethod(NSEvent.class, @selector(pressedMouseButtons)), (IMP)pressed);
        app = [TestApp new];
        app.mainMenu = [NSMenu new];
        NSMenu *edit = [NSMenu new];
        [app.mainMenu addItemWithTitle:@"Edit" action:nil keyEquivalent:@""].submenu = edit;
        NSMenuItem *all = [edit addItemWithTitle:@"Select All" action:nil keyEquivalent:@"a"];
        NSMenuItem *quit = [edit addItemWithTitle:@"Quit" action:nil keyEquivalent:@"q"];
        quit.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagOption;
        install_mouse_monitor_main();
        assert(monitor);

        // Command+A walks to the left; Command+Option+Q still quits.
        assert(!all.keyEquivalent.length && quit.keyEquivalent.length);
        set_mouse_captured_main(1);
        assert(!pointer_free && cursor_hidden);

        // A click wheel: a notch is a notch however far macOS says it went, and down is towards the hand with
        // "Natural scrolling" on or off. Shift, held to run, turns the scroll sideways and changes nothing.
        assert(wheel(1, 0, 1, 0, 0, 0) == 1 && wheel(7, 0, 1, 0, 0, 0) == 1 && wheel(-1, 0, 1, 0, 0, 0) == -1);
        assert(wheel(-1, 0, 0, 0, 0, 0) == 1 && wheel(1, 0, 0, 0, 0, 0) == -1);
        assert(wheel(1, 0, 1, 0, 0, kCGEventFlagMaskShift) == 1);

        // A swipe on a trackpad: one notch once it is clearly one, another after 100 points, none while it rolls on.
        double notches = 0;
        for (int i = 0; i < 10; i++) notches += wheel(8, 1, 1, i ? 2 : 1, 0, 0); // 80 points
        assert(notches == 1);
        for (int i = 0; i < 10; i++) notches += wheel(8, 1, 1, 2, 0, 0); // 160
        assert(notches == 2);
        for (int i = 0; i < 20; i++) notches += wheel(20, 1, 1, 0, 2, 0);
        assert(notches == 2);
        assert(wheel(-20, 1, 1, 1, 0, 0) == -1); // the next one, the other way

        // Buttons: a press is there at the next poll even if it is over by then. The two at the side have bits of their own,
        // beside the others and without a word on the click's pressure; one more is nothing.
        give(CGEventCreateMouseEvent(NULL, kCGEventLeftMouseDown, CGPointMake(5, 5), 0));
        assert(button(kCGEventLeftMouseUp, 0) == 1 && polled().buttons == 0);
        assert(button(kCGEventRightMouseDown, 1) == 2 && button(kCGEventRightMouseUp, 1) == 0);
        assert(button(kCGEventOtherMouseDown, 2) == 4);
        for (CGMouseButton side = 3; side < 7; side++) {
            u64 bit = side < 5 ? 1u << side : 0;
            assert(button(kCGEventOtherMouseDown, side) == (4 | bit) && button(kCGEventOtherMouseUp, side) == 4);
        }
        assert(button(kCGEventOtherMouseUp, 2) == 0 && button(kCGEventOtherMouseDown, 5) == 0);
        const u64 clicks = press_downs;
        assert(button(kCGEventOtherMouseDown, 4) == 16 && button(kCGEventLeftMouseDown, 0) == 17 && button(kCGEventLeftMouseUp, 0) == 16);
        assert(button(kCGEventOtherMouseUp, 4) == 0 && press_downs == clicks + 1);

        // F8 gives the pointer back, but not again and again while it is held.
        key(100, 1);
        assert(polled().captured);
        key(100, 0);
        assert(!polled().captured && pointer_free && !cursor_hidden);

        // The focus goes while the player runs: the pointer is free, and the window holds no key any more.
        TestWindow *window = [TestWindow new];
        window.contentView = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 640, 360)];
        app.delegate = [TestController new];
        mouse_window = (NSWindow *)(id)window;
        set_mouse_captured_main(1);
        window.flags = NSEventModifierFlagShift | NSEventModifierFlagCommand;
        assert(!captured_after(NSApplicationDidResignActiveNotification) && pointer_free);
        assert(!(window.flags & (NSEventModifierFlagShift | NSEventModifierFlagCommand)));
        NSEvent *again = [app.delegate lastFlagsChanged];
        assert(again && !(again.modifierFlags & (NSEventModifierFlagShift | NSEventModifierFlagCommand)));

        // It comes back, to the window first and then to the app: the mouse needs no click. A menu made by then is as before.
        all.keyEquivalent = @"a";
        window.key = YES;
        assert(!captured_after(NSWindowDidBecomeKeyNotification) && !all.keyEquivalent.length);
        app.active = YES;
        assert(captured_after(NSApplicationDidBecomeActiveNotification) && !pointer_free);

        // Beside the picture, on the title bar or another display, the pointer is left alone until a click into it.
        for (NSNumber *y in @[@370, @-20]) {
            assert(!captured_after(NSApplicationDidResignActiveNotification));
            window.mouseLocationOutsideOfEventStream = NSMakePoint(300, y.doubleValue);
            assert(!captured_after(NSApplicationDidBecomeActiveNotification) && pointer_free && !cursor_hidden);
            window.mouseLocationOutsideOfEventStream = NSMakePoint(300, 200);
            set_mouse_captured_main(1);
        }

        // With a button down the click decides, and a pointer the player had taken back stays with the player.
        assert(!captured_after(NSApplicationDidResignActiveNotification));
        buttons_down = 1;
        assert(!captured_after(NSApplicationDidBecomeActiveNotification));
        buttons_down = 0;
        assert(!captured_after(NSApplicationDidResignActiveNotification));
        assert(!captured_after(NSApplicationDidBecomeActiveNotification) && pointer_free);

        // The arrow hides itself after an idle spell, but only with the switch on and our window in front. It is set to
        // come back by itself on the next move, so it can never get stuck, and a menu on another window keeps its pointer.
        window.key = YES;
        app.active = YES;
        set_mouse_captured_main(0);
        cursor_hidden = 0;
        cursor_idle_start_main();
        assert(!cursor_hidden && !cursor_idle_running);      // off by default: nothing starts, the arrow stays
        setenv("WINMAC_CURSOR_IDLE_HIDE", "3", 1);
        cursor_idle_start_main();
        assert(cursor_hidden && cursor_idle_running);        // on, our window in front, idle: hidden until it moves
        cursor_hidden = 0;
        window.key = NO;
        cursor_idle_tick_main();
        assert(!cursor_hidden);                              // our window is not in front: left alone
        unsetenv("WINMAC_CURSOR_IDLE_HIDE");

        steam();
    }
}
OBJC
} > "$tmp/check.m"

/usr/bin/clang -fobjc-arc -Wall -Wextra -Werror -framework AppKit "$tmp/check.m" -o "$tmp/check"
"$tmp/check" 2> "$tmp/said" || { cat "$tmp/said" >&2; exit 1; }
# However much Steam makes, the log has one line about it.
[ "$(grep -c 'Steam makes a mouse and keys' "$tmp/said")" = 1 ]
# "Mouse beside the controller" off: the title gets nothing of it (gameinput.rs), but the pointer goes and comes back as ever.
WINMAC_MOUSE_PAD=pointer "$tmp/check"
# What Steam makes of a controller counts again.
WINMAC_PAD_ECHO=0 "$tmp/check"
echo "Mouse event tests passed"
