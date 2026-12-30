// error-reason.h: why the GPU ended an order. Included by metal-bridge.sh ahead of the guard against a GPU that hangs.
//
// The error of a Metal 4 queue has the code of a timeout (1) for an order that hung, for one that fell together with another one, and for each that macOS no longer runs because of those before it. Which of these it was
// is in the error it was made from (NSUnderlyingErrorKey). The older queues have it in their text: "Caused GPU Timeout Error (00000002:kIOGPUCommandBufferCallbackErrorTimeout)".
//
// It changes nothing, it is only said: behind the code in the lines about an error, and as one more number in the GPUCLOCK line of an order that failed.
static const char *er_name(long code)               // the words are those of the names in the texts of the older queues
{
    switch (code) {
    case 2: return "timeout";
    case 3: return "hang";
    case 4: return "submissions ignored";
    case 5: return "innocent victim";
    case 8: return "out of memory";
    case 9: return "invalid resource";
    case 11: return "page fault";
    case 12: return "too many viewports for a picture in tile memory only";
    case 13: return "too much geometry for a picture in tile memory only";
    case 14: return "impacting interactivity";
    default: return NULL;
    }
}
// 0: the error does not say. Only what comes from the GPU's driver counts: another part of macOS numbers its errors its own way. The text is taken as it lies in the error. Asked for its description, an
// error that has none makes one up, and looks for bundles and languages on the way: too much for a handler that a thousand orders come back to.
static long er_code(NSError *e)
{
    for (int i = 0; e && i < 4; i++) {
        if (e.code > 0 && [e.domain hasPrefix:@"IOGPU"]) return (long)e.code;
        NSString *const own = e.userInfo[NSLocalizedDescriptionKey];
        const char *const text = [own isKindOfClass:NSString.class] ? own.UTF8String : NULL, *const at = text ? strstr(text, ":kIOGPU") : NULL;
        unsigned code = 0;
        if (at && at - text >= 9 && at[-9] == '(' && sscanf(at - 8, "%8x", &code) == 1 && code) return (long)code;
        NSError *const inner = e.userInfo[NSUnderlyingErrorKey];
        e = [inner isKindOfClass:NSError.class] ? inner : nil;
    }
    return 0;
}
// How many orders ended because a render pass that draws into tile memory only (memoryless) would have had to be interrupted: macOS has two sentences for that (12, 13), and both say "to support memoryless render
// pass attachments". The one pass here that does so asks for it and then draws into memory (wire_tile_for in wire-overlay.h).
static _Atomic int er_interrupted;
static void er_count(long code) { if (code == 12 || code == 13) atomic_fetch_add(&er_interrupted, 1); }
// Who looks what lay at the address when an order of this submission ended with a page fault (fault-address.h). Tests that take in the guard without that file go without.
static void (*er_page_fault)(unsigned long long submission);
// ", inner 3, hang", to go behind the code. Nothing if the error did not say.
enum { ER_TEXT = 96 };
static const char *er_text(long code, char text[ER_TEXT])
{
    text[0] = 0;
    const char *const name = er_name(code);
    if (code) snprintf(text, ER_TEXT, ", inner %ld%s%s", code, name ? ", " : "", name ?: "");
    return text;
}
// The same for the line that has the error's own text. It also says what else is in the error, so that a log shows whether the reason is missing or only somewhere else.
static const char *er_whole(NSError *e, char text[ER_TEXT])
{
    const long code = er_code(e);
    if (code) return er_text(code, text);
    NSError *const inner = e.userInfo[NSUnderlyingErrorKey];
    if ([inner isKindOfClass:NSError.class]) snprintf(text, ER_TEXT, ", inner %s %ld", inner.domain.UTF8String ?: "?", (long)inner.code);
    else snprintf(text, ER_TEXT, ", no inner error");
    return text;
}
