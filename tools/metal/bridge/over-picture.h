// over-picture.h: a few words over the picture, for what only the player can do about it, and only while the game runs. Included by metal-bridge.sh ahead of slow-passes.h, which knows when.
//
// There is one case so far. The graphics chip has an error, the game goes on, and from then on every picture takes three to four times as long. In the logs of two players with an M3 it stayed so to the end: 21 and 24
// frames a second became 7 and 8, and the clock of the chip was at 338 instead of 1,376 MHz although it had more to do than it could. An M4 is as fast as before a few seconds later. Nothing in here can turn the clock up
// again, macOS does that. The next session is a fast one again as far as anybody knows, so whoever goes on playing at 7 frames a second only waits for something that does not come.
//
// The words are a layer in front of the title's, which macOS puts over the picture: no command and no shader of the title changes, and nobody waits for them. They go away by themselves.
// WINMAC_SLOW_NOTE=0: nobody says it.
#define OV_AFTER 60000000000ull                      // ns: pictures that get slow so long after an error are slow because of it
#define OV_SHOWN 25.                                 // s
static CALayer *ov_box;                              // on the main thread
static int ov_on(void)
{
    static int on = -1;
    if (on < 0) { const char *e = getenv("WINMAC_SLOW_NOTE"); on = !e || e[0] != '0'; }
    return on;
}
// Below the camera, in the middle, as wide as it needs to be. The layer of the title counts in points of the window.
static void ov_show_main(NSString *text, double seconds)
{
    if (!layer) return;
    const CGSize window = layer.bounds.size;
    if (window.width < 200 || window.height < 150) return;
    NSView *const view = (__bridge NSView *)metal_view;
    const CGFloat scale = [view isKindOfClass:[NSView class]] && view.window ? view.window.backingScaleFactor : 2, letters = fmax(14, round(window.height / 46)), edge = round(letters * .8);
    NSMutableParagraphStyle *const middle = [NSMutableParagraphStyle new];
    middle.alignment = NSTextAlignmentCenter;
    NSAttributedString *const words = [[NSAttributedString alloc] initWithString:text attributes:@{ NSFontAttributeName: [NSFont systemFontOfSize:letters weight:NSFontWeightSemibold],
                                                                                                    NSForegroundColorAttributeName: NSColor.whiteColor, NSParagraphStyleAttributeName: middle }];
    const CGRect need = [words boundingRectWithSize:CGSizeMake(fmin(window.width * .8, letters * 38), window.height / 2) options:NSStringDrawingUsesLineFragmentOrigin];
    const CGSize in = CGSizeMake(ceil(need.size.width) + 2, ceil(need.size.height) + 2), box = CGSizeMake(in.width + 2 * edge, in.height + 2 * edge);
    const CGFloat top = beside_camera_main() + edge, y = layer.contentsAreFlipped ? top : window.height - top - box.height;
    CATextLayer *const line = [CATextLayer layer];
    line.string = words;
    line.wrapped = YES;
    line.alignmentMode = kCAAlignmentCenter;
    line.contentsScale = scale;
    line.frame = CGRectMake(edge, edge, in.width, in.height);
    CALayer *const all = [CALayer layer];
    all.backgroundColor = [NSColor colorWithSRGBRed:0 green:0 blue:0 alpha:.8].CGColor;
    all.cornerRadius = edge;
    all.contentsScale = scale;
    all.zPosition = 1000;
    all.frame = CGRectMake(round((window.width - box.width) / 2), y, box.width, box.height);
    [all addSublayer:line];
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    [ov_box removeFromSuperlayer];
    [layer addSublayer:all];
    [CATransaction commit];
    ov_box = all;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(seconds * 1e9)), dispatch_get_main_queue(), ^{ WM_X86_ORDER
        if (ov_box != all) return;                   // there are newer ones
        [CATransaction begin];
        [CATransaction setDisableActions:YES];
        [all removeFromSuperlayer];
        [CATransaction commit];
        ov_box = nil;
    });
}
// The pictures have just become slow. 1: because of an error, and the player gets to read it. Any thread; it does not wait for the window.
static int ov_slow(void)
{
    const u64 error = atomic_load_explicit(&hf_fehler_zuletzt, memory_order_relaxed);
    if (!error || now_ns() - error > OV_AFTER || !ov_on()) return 0;
    dispatch_async(dispatch_get_main_queue(), ^{ WM_X86_ORDER
        ov_show_main(@"The graphics chip had an error, and macOS has kept it slow since then.\nSave, quit the game and start it again.", OV_SHOWN);
    });
    return 1;
}
