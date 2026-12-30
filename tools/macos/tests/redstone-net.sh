#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# tools/metal/bridge/redstone-net.h without a graphics chip and without a file of AMD's: it reads a made-up folder, refuses every broken one without falling over it,
# takes the right way for each chip and the right plan for each size, and puts the steps in the right order with the right textures. Stand-ins take the place of every
# Metal object.
set -eu
here="$(cd "$(dirname "$0")/../../metal/bridge" && pwd)"
work="$(mktemp -d)"
trap 'rm -r "$work"' EXIT
# In place of the library that asks Core ML (tools/macos/redstone/engine.sh): one that only answers when it is told to
cat > "$work/engine.c" <<'C'
#include <stdio.h>
#include <string.h>
#include <unistd.h>
static _Atomic int answers, gone;
static int it;
void answer(int yes) { answers = yes; }
int closed(void) { return gone; }
int rs_engine_version(void) { return 1; }
void *rs_engine_open(const char *folder, unsigned w, unsigned h, int untested, char *why, size_t n)
{
    if (!strcmp(folder, "/no")) { snprintf(why, n, "a made-up reason"); return NULL; }
    while (!strcmp(folder, "/never") && !answers) usleep(1000);
    return w == 1920 && h == 1080 && !untested ? &it : NULL;
}
void rs_engine_close(void *me) { while (!answers) usleep(1000); gone += me == &it; }
void *rs_engine_surface(void *me, int which, unsigned *w, unsigned *h) { *w = 10u + (unsigned)which; *h = 7; return NULL; }
int rs_engine_run(void *me, int which, char *why, size_t n) { snprintf(why, n, "network %d", which); return which == 0; }
C
cat > "$work/test.mm" <<'MM'
#define folder folder_of_the_bridge
#define refused refused_by_the_bridge
#include "redstone-glue.h"
#undef folder
#undef refused
#include "redstone-between.h"
static int bad = 0, checked = 0;
static void is(bool good, const std::string &what) { checked++; if (!good) { bad++; printf("not so: %s\n", what.c_str()); } }

// What the stand-ins were told, one word each.
static std::vector<std::string> told;
static std::string all() { std::string s; for (const auto &t : told) s += (s.empty() ? "" : " ") + t; return s; }
static void tell(const std::string &s) { told.push_back(s); }

@interface Thing : NSObject
@property(copy) NSString *label;
@property(strong) id device;
@property NSUInteger length, width, height;
@property MTLPixelFormat pixelFormat;
@property MTLTextureType textureType;
@property MTLTextureUsage usage;
@property MTLStorageMode storageMode;
@property(getter=isFramebufferOnly) BOOL framebufferOnly;
@property(strong) NSMutableData *data;
@property NSUInteger threadExecutionWidth, maxTotalThreadsPerThreadgroup;
@end
@implementation Thing
- (void *)contents { return self.data.mutableBytes; }
@end
static std::string name(id x) { const char *s = [(Thing *)x label].UTF8String; return s ? s : "?"; }
static std::string shorter(std::string s) { return s.rfind("Redstone ", 0) == 0 ? s.substr(9) : s; }

static std::vector<float> longest;             // the last long list of numbers a program was given. Of each only the first six are told

@interface Encoder : NSObject { @public NSString *program; id flags; bool quiet; int broken_check; }
@property(copy) NSString *label;
@end
@implementation Encoder
- (void)setComputePipelineState:(Thing *)p { program = p.label; if (!quiet) tell("[" + name(p)); }
- (void)setBuffer:(Thing *)b offset:(NSUInteger)at atIndex:(NSUInteger)i { flags = b; if (!quiet) tell(rsnet::text("b%lu=%s+%lu", (unsigned long)i, shorter(name(b)).c_str(), (unsigned long)at)); }
- (void)setBufferOffset:(NSUInteger)at atIndex:(NSUInteger)i { tell(rsnet::text("b%lu+%lu", (unsigned long)i, (unsigned long)at)); }
- (void)setBytes:(const void *)p length:(NSUInteger)n atIndex:(NSUInteger)i
{
    if (n > 128) { longest.resize(n / 4); memcpy(longest.data(), p, n / 4 * 4); }
    std::string s = rsnet::text("n%lu=", (unsigned long)i);
    for (NSUInteger k = 0; k + 4 <= n && k < 24; k += 4) { uint32_t v; memcpy(&v, (const char *)p + k, 4); s += rsnet::text("%s%x", k ? "," : "", v); }
    tell(s);
}
- (void)setTexture:(Thing *)t atIndex:(NSUInteger)i { tell(rsnet::text("t%lu=%s", (unsigned long)i, shorter(name(t)).c_str())); }
- (void)setThreadgroupMemoryLength:(NSUInteger)n atIndex:(NSUInteger)i { (void)n; (void)i; }
- (void)setSamplerState:(Thing *)s atIndex:(NSUInteger)i { tell(rsnet::text("s%lu=%s", (unsigned long)i, name(s).c_str())); }
- (void)dispatchThreadgroups:(MTLSize)g threadsPerThreadgroup:(MTLSize)t
{
    if (quiet) { if (!broken_check) memset([(Thing *)flags contents], 0, 128); return; }
    tell(rsnet::text("%lux%lux%lu]", (unsigned long)g.width, (unsigned long)g.height, (unsigned long)g.depth)); (void)t;
}
- (void)dispatchThreads:(MTLSize)g threadsPerThreadgroup:(MTLSize)t { tell(rsnet::text("grid%lux%lu%s]", (unsigned long)g.width, (unsigned long)g.height, t.width * t.height * t.depth <= 1024 ? "" : " TOO-MANY-AT-ONCE")); }
- (void)dispatchThreadgroupsWithIndirectBuffer:(Thing *)b indirectBufferOffset:(NSUInteger)at threadsPerThreadgroup:(MTLSize)t { tell(rsnet::text("%s+%lu]", shorter(name(b)).c_str(), (unsigned long)at)); (void)t; }
- (void)memoryBarrierWithScope:(MTLBarrierScope)scope { tell(scope == (MTLBarrierScopeBuffers | MTLBarrierScopeTextures) ? "|" : "half-a-barrier"); }
- (void)waitForFence:(id)f { tell("wait"); (void)f; }
- (void)updateFence:(id)f { tell("signal"); (void)f; }
- (void)endEncoding { if (!quiet) tell("end"); }
- (void)fillBuffer:(Thing *)b range:(NSRange)r value:(uint8_t)v { if (r.length != b.length || v) tell("not-all-zero"); tell("zero:" + shorter(name(b))); }
- (void)copyFromBuffer:(id)b sourceOffset:(NSUInteger)o sourceBytesPerRow:(NSUInteger)r sourceBytesPerImage:(NSUInteger)im sourceSize:(MTLSize)s toTexture:(Thing *)t destinationSlice:(NSUInteger)a destinationLevel:(NSUInteger)l destinationOrigin:(MTLOrigin)at
{ (void)b; (void)o; (void)r; (void)a; (void)l; (void)at; if (s.width != t.width || s.height != t.height || im < r * s.height) tell("not-all-zero"); tell("zero:" + shorter(name(t))); }
- (void)copyFromTexture:(Thing *)f sourceSlice:(NSUInteger)a sourceLevel:(NSUInteger)b sourceOrigin:(MTLOrigin)c sourceSize:(MTLSize)s toTexture:(Thing *)t destinationSlice:(NSUInteger)d destinationLevel:(NSUInteger)e destinationOrigin:(MTLOrigin)g
{ (void)a; (void)b; (void)c; (void)s; (void)d; (void)e; (void)g; tell("copy:" + name(f) + ">" + shorter(name(t))); }
@end

@interface Commands : NSObject { @public bool quiet; int broken_check, fails; }
@property(strong) id device, commandQueue;
@property MTLCommandBufferStatus status;
@property(readonly) NSError *error;
@end
@implementation Commands
- (NSError *)error { return nil; }
- (id)computeCommandEncoder { Encoder *e = [Encoder new]; e->quiet = quiet; e->broken_check = broken_check; if (!quiet) tell("begin"); return e; }
- (id)blitCommandEncoder { Encoder *e = [Encoder new]; e->quiet = quiet; return e; }
- (void)commit { self.status = fails ? MTLCommandBufferStatusError : MTLCommandBufferStatusCompleted; }
- (void)addCompletedHandler:(void (^)(id))done { (void)done; }
- (void)waitUntilCompleted {}
@end
@interface Queue : NSObject { @public bool quiet; }
@property(strong) id device;
@end

// A chip of family `family`. Texts with the word BROKEN are not compiled, programs with narrow in their name run 16 wide.
@interface Chip : NSObject { @public int family, broken_check, fails; NSMutableArray *sources; NSMutableSet *macros; }
@end
@interface Library : NSObject { @public NSString *text; id chip; }
@end
@implementation Queue
- (id)commandBuffer { Commands *c = [Commands new]; Chip *chip = self.device; c.device = chip; c.commandQueue = self; c->quiet = quiet; c->broken_check = chip->broken_check; c->fails = chip->fails; return c; }
@end
@implementation Library
- (id)newFunctionWithName:(NSString *)n { if (![text containsString:[NSString stringWithFormat:@"<%@>", n]] && ![text containsString:[NSString stringWithFormat:@"kernel void %@(", n]]) return nil; Thing *f = [Thing new]; f.label = n; return f; }
@end
@implementation Chip
- (BOOL)supportsFamily:(MTLGPUFamily)f { return f <= 1000 + family; }
- (id)newLibraryWithSource:(NSString *)s options:(MTLCompileOptions *)o error:(NSError **)e
{
    @synchronized(self) { [sources addObject:[NSString stringWithFormat:@"%lx/%ld/%ld", (unsigned long)o.languageVersion, (long)o.mathMode, (long)o.mathFloatingPointFunctions]];
        NSMutableArray *m = [NSMutableArray new]; for (NSString *k in [o.preprocessorMacros.allKeys sortedArrayUsingSelector:@selector(compare:)]) [m addObject:[NSString stringWithFormat:@"%@=%@", k, o.preprocessorMacros[k]]];
        [macros addObject:[m componentsJoinedByString:@" "]]; }
    if ([s containsString:@"BROKEN"]) { *e = [NSError errorWithDomain:@"test" code:1 userInfo:@{ NSLocalizedDescriptionKey: @"no such word" }]; return nil; }
    Library *l = [Library new]; l->text = s; l->chip = self; return l;
}
- (id)newComputePipelineStateWithFunction:(Thing *)f error:(NSError **)e { (void)e; Thing *p = [Thing new]; p.label = f.label; p.threadExecutionWidth = [f.label containsString:@"narrow"] ? 16 : 32; p.maxTotalThreadsPerThreadgroup = 1024; return p; }
- (id)newBufferWithLength:(NSUInteger)n options:(MTLResourceOptions)o { Thing *b = [Thing new]; b.device = self; b.length = n; b.label = @"plain"; if (!(o & MTLResourceStorageModePrivate)) b.data = [NSMutableData dataWithLength:n]; return b; }
- (id)newBufferWithBytes:(const void *)p length:(NSUInteger)n options:(MTLResourceOptions)o { Thing *b = [self newBufferWithLength:n options:o]; memcpy(b.contents, p, n); b.label = @"const"; return b; }
- (id)newTextureWithDescriptor:(MTLTextureDescriptor *)d { Thing *t = [Thing new]; t.device = self; t.width = d.width; t.height = d.height; t.pixelFormat = d.pixelFormat; t.textureType = d.textureType; t.usage = d.usage; t.storageMode = d.storageMode; return t; }
- (id)newTextureWithDescriptor:(MTLTextureDescriptor *)d iosurface:(IOSurfaceRef)s plane:(NSUInteger)n { return s && !n && d.pixelFormat == MTLPixelFormatR16Float && d.storageMode == MTLStorageModeShared ? [self newTextureWithDescriptor:d] : nil; }
- (id)newSamplerStateWithDescriptor:(MTLSamplerDescriptor *)d { Thing *s = [Thing new]; s.label = d.minFilter == MTLSamplerMinMagFilterLinear ? @"linear" : @"nearest"; return s; }
- (id)newCommandQueue { Queue *q = [Queue new]; q.device = self; q->quiet = true; return q; }
@end

static NSString *folder;
static NSString *sum_of(NSData *d) { unsigned char h[32]; CC_SHA256(d.bytes, CC_LONG(d.length), h); NSMutableString *s = [NSMutableString new]; for (int i = 0; i < 32; i++) [s appendFormat:@"%02x", h[i]]; return s; }
static NSMutableDictionary *files;
static void put(NSString *name, NSData *data) { [data writeToFile:[folder stringByAppendingPathComponent:name] atomically:NO]; files[name] = sum_of(data); }
static void finish() { [[NSJSONSerialization dataWithJSONObject:@{ @"v": @1, @"made_by": @"test", @"files": files } options:0 error:nil] writeToFile:[folder stringByAppendingPathComponent:@"redstone.json"] atomically:NO]; }
static NSData *words(NSString *s) { return [s dataUsingEncoding:NSUTF8StringEncoding]; }
// Two sizes: the larger one has other groups and textures and no steps of ours.
static NSString *const PLAN = @R"({"v":2,"sources":{"net":{"file":"net.metal","std":[3,1]},"deep":{"file":"deep.metal","std":[3,1]},"picture":{"file":"picture.metal","std":[3,1],"functions":"fast"}},
 "displays":{"1920x1080":{"clean":[1280,720],SIZED},"2560x1440":{LARGER}}})";
static NSString *const SIZED = @R"("buffers":{"scratch":1024,"lists":32},
 "textures":{"motion_now":{"format":"RG16Float","size":[64,36]},"motion_before":{"format":"RG16Float","size":[64,36]},"splat":{"format":"RG32Uint","size":[64,36],"atomic":true}},
 "constants":{"sizes":"0100000002000000"},
 "frame":{"dilate":{"bytes":24,"start":"000000000000000007000000000000000000000000000000","fields":{"jitter_fix":0,"motion_scale":16}},"net":{"bytes":8,"start":"0500000009000000","fields":{"reset":4}}},
 "swap":[["motion_now","motion_before"]],
 "ways":{"m5":{"family":10,"check":["deep","deep_check"],"weights":"deep.bin","steps":[STEPS1]},"simd":{"family":9,"weights":"net.bin","steps":[STEPS2]},"simd32":{"family":7,"weights":"net.bin","steps":[STEPS3]}})";
static NSString *steps(NSString *source)
{
    return [[NSString stringWithFormat:@"%@", @R"(
 {"at":"1","source":"picture","kernel":"dilate","jitter":"dilate_jitter","groups":[80,45,1],"threads":[8,8,1],"bind":[["frame",0,"dilate"],["texture",0,"motion"],["texture",1,"motion_now"],["sampler",0,"nearest"]]},
 {"at":"2","source":"picture","kernel":"carry","groups":[8,4,1],"threads":[8,8,1],"bind":[["buffer",0,"camera"],["texture",0,"motion_before"],["texture",1,"splat"]]},
 {"at":"3","source":"NET","kernel":"layer_a","groups":[4,5,6],"threads":[32,1,1],"bind":[["buffer",0,"weights"],["buffer",1,"scratch"],["const",2,"sizes"]],"free":true},
 {"at":"4","source":"NET","kernel":"layer_b","groups":[1,2,3],"threads":[128,1,1],"bind":[["buffer",0,"weights",256],["buffer",1,"scratch"],["const",2,"sizes"]]},
 {"at":"5","source":"picture","kernel":"blend","groups":[240,135,1],"threads":[8,8,1],"bind":[["texture",0,"color_before"],["texture",1,"color"],["texture",7,"output"],["frame",1,"net"],["sampler",0,"color"]],"when":"first"},
 {"at":"6","source":"picture","kernel":"own_begin","grid":[8,1,1],"threads":[8,1,1],"bind":[["buffer",0,"lists"]],"when":"history"},
 {"at":"7","source":"picture","kernel":"own_narrow","any_width":true,"grid":[60,34,1],"threads":[8,8,1],"bind":[["texture",9,"depth_before_full"]],"when":"history","free":true},
 {"at":"8","source":"picture","kernel":"own_end","indirect":["lists",12],"threads":[8,8,1],"bind":[["texture",7,"output"]],"when":"history"})"] stringByReplacingOccurrencesOfString:@"NET" withString:source];
}
static NSString *instead(NSString *s, NSString *a, NSString *b) { return [s stringByReplacingOccurrencesOfString:a withString:b]; }
static NSString *sized() { return instead(instead(instead(SIZED, @"STEPS1", steps(@"deep")), @"STEPS2", steps(@"net")), @"STEPS3", steps(@"net")); }
static NSString *whole()
{
    NSString *larger = instead(instead(instead(sized(), @"[64,36]", @"[85,48]"), @"[80,45,1]", @"[107,60,1]"), @"[240,135,1]", @"[320,180,1]");
    return instead(instead(PLAN, @"SIZED", sized()), @"LARGER", larger);
}
static void make_folder(NSString *plan = nil)
{
    files = [NSMutableDictionary new];
    put(@"plan.json", words(plan ?: whole()));
    put(@"net.metal", words(@"<layer_a> <layer_b>"));
    put(@"deep.metal", words(@"<layer_a> <layer_b> <deep_check>"));
    put(@"picture.metal", words(@"<dilate> <dilate_jitter> <carry> <blend> <own_begin> <own_narrow> <own_end>"));
    put(@"net.bin", [NSMutableData dataWithLength:512]);
    put(@"deep.bin", [NSMutableData dataWithLength:512]);
    finish();
}
// The same picture in three acts, for the way over the Neural Engine. It lies in a folder below the other one, with sums of its own.
static NSString *const THREE = @R"({"v":1,"display":[1920,1080],"of":"OF","sources":{"neural":{"file":"neural.metal","std":[3,1]}},
 "surfaces":{"neural_pictures":[64,96],"neural_way":[64,48],"neural_warped":[120,1632],"neural_shares":[120,340]},
 "acts":[[{"at":"1","source":"picture","kernel":"dilate","jitter":"dilate_jitter","groups":[80,45,1],"threads":[8,8,1],"bind":[["frame",0,"dilate"],["texture",0,"motion"],["texture",1,"motion_now"],["sampler",0,"nearest"]]},
   {"at":"2","source":"picture","kernel":"carry","groups":[8,4,1],"threads":[8,8,1],"bind":[["buffer",0,"camera"],["texture",0,"motion_before"],["texture",1,"splat"]]},
   {"at":"neural","source":"neural","kernel":"small_narrow","any_width":true,"groups":[2,16,1],"threads":[32,1,1],"bind":[["buffer",0,"scratch"],["texture",0,"neural_pictures"]]}],
  [{"at":"neural","source":"neural","kernel":"way","groups":[8,4,1],"threads":[8,8,1],"bind":[["texture",0,"neural_way"],["texture",1,"splat"]]},
   {"at":"neural","source":"neural","kernel":"warped","groups":[4,68,1],"threads":[32,1,1],"bind":[["buffer",0,"scratch"],["texture",0,"neural_warped"],["texture",1,"color_before"],["frame",1,"net"]]}],
  [{"at":"neural","source":"neural","kernel":"shares","groups":[4,68,1],"threads":[32,1,1],"bind":[["buffer",0,"scratch"],["texture",0,"neural_shares"]]},
   {"at":"5","source":"picture","kernel":"blend","groups":[240,135,1],"threads":[8,8,1],"bind":[["texture",0,"color_before"],["texture",1,"color"],["texture",7,"output"],["frame",1,"net"],["sampler",0,"color"]],"when":"first"},
   {"at":"6","source":"picture","kernel":"own_begin","grid":[8,1,1],"threads":[8,1,1],"bind":[["buffer",0,"lists"]],"when":"history"},
   {"at":"8","source":"picture","kernel":"own_end","indirect":["lists",12],"threads":[8,8,1],"bind":[["texture",7,"output"]],"when":"history"}]]})";
static RSSurface fields[rsnet::SURFACES] = { { (IOSurfaceRef)1, 64, 96 }, { (IOSurfaceRef)2, 64, 48 }, { (IOSurfaceRef)3, 120, 1632 }, { (IOSurfaceRef)4, 120, 340 } };
static NSString *three() { return [THREE stringByReplacingOccurrencesOfString:@"\"OF\"" withString:[NSString stringWithFormat:@"\"%@\"", files[@"plan.json"]]]; }
static NSString *below() { return [folder stringByAppendingPathComponent:@"neural"]; }
static void make_below(NSString *plan)
{
    NSString *const above = folder; NSMutableDictionary *const his = files;
    folder = below(); files = [NSMutableDictionary new];
    [NSFileManager.defaultManager createDirectoryAtPath:folder withIntermediateDirectories:YES attributes:nil error:nil];
    put(@"plan.json", words(plan)); put(@"neural.metal", words(@"<small_narrow> <way> <warped> <shares>")); finish();
    folder = above; files = his;
}
static Chip *chip(int family) { Chip *c = [Chip new]; c->family = family; c->sources = [NSMutableArray new]; c->macros = [NSMutableSet new]; return c; }
static char why[400];
static const RSSize USUAL = { 1920, 1080, 1280, 720 };
static RSNet *open(Chip *c, const char *way = nullptr, RSSize size = USUAL, MTLPixelFormat format = MTLPixelFormatBGRA8Unorm) { why[0] = 0; told.clear(); return rs_open((id<MTLDevice>)c, folder, format, size, way, why, sizeof why); }
static void refused(const std::string &what, const char *words_of_it) { RSNet *n = open(chip(10)); is(!n && strstr(why, words_of_it), what + ", but: " + (n ? "taken" : why)); rs_close(n); }

// Every value of a plan becomes something else, one after the other. None may be fallen over, and what is taken has to be whole. Both sizes are read each time: a value
// that only one of them uses has to be found by that one.
static int twisted = 0, taken = 0;
static const RSSize BOTH[] = { { 1920, 1080, 1280, 720 }, { 2560, 1440, 1280, 720 } };
static void twist(id root, id at, void (^set)(id));
static RSNet *beside;                            // the net the twisted acts are for
static bool whole_step(const rsnet::Step &s, size_t programs, size_t buffers, size_t textures, const rsnet::Plan &p)
{
    bool fine = s.run >= 0 && size_t(s.run) < programs && s.jitter < int(programs) && s.threads.width * s.threads.height * s.threads.depth <= 1024;
    for (const auto &b : s.binds) fine = fine && b.slot < rsnet::SLOTS && (b.kind != rsnet::Buffer || b.which < buffers) && (b.kind != rsnet::Texture || b.which < textures) &&
        (b.kind != rsnet::Const || b.which < p.consts.size()) && (b.kind != rsnet::Frame || b.which < p.frames.size());
    return fine && (s.how != rsnet::Indirect || s.lists_at + 12 <= p.buffers.at(s.lists - rsnet::OwnBuffers).bytes);
}
static void one_of_acts(NSData *d)
{
    rsnet::Way way = beside->way;
    way.steps.clear();
    rsnet::Acts acts;
    std::map<std::string, rsnet::Source> sources;
    std::string wrong;
    if (!rsnet::read_acts(d, beside->plan, [files[@"plan.json"] UTF8String], fields, way, acts, sources, wrong)) { if (wrong.empty()) is(false, "refused acts say why"); return; }
    taken++;
    bool fine = acts.end[2] == acts.steps.size() && acts.end[0] && acts.end[0] < acts.end[1] && acts.end[1] < acts.end[2];
    for (const auto &s : acts.steps) fine = fine && whole_step(s, way.programs.size(), beside->plan.buffers.size() + 2, beside->plan.textures.size() + 6 + rsnet::SURFACES, beside->plan);
    for (size_t i = beside->way.programs.size(); i < way.programs.size(); i++) fine = fine && sources.count(way.programs[i].source);
    if (!fine) is(false, "acts that are taken are whole");
}
static void one(id root)
{
    NSData *d = [NSJSONSerialization dataWithJSONObject:root options:0 error:nil];
    if (beside) { twisted++; one_of_acts(d); return; }
    bool both = true;
    twisted++;
    for (const RSSize &size : BOTH) {
        rsnet::Plan p;
        std::string wrong;
        if (!rsnet::read_plan(d, size, p, wrong)) { both = false; if (wrong.empty()) is(false, "a refused plan says why"); continue; }
        for (const auto &w : p.ways) for (const auto &s : w.second.steps) {
            bool fine = s.run >= 0 && size_t(s.run) < w.second.programs.size() && s.jitter < int(w.second.programs.size()) && s.threads.width * s.threads.height * s.threads.depth <= 1024;
            fine = fine && (s.how != rsnet::Indirect || s.lists_at + 12 <= p.buffers.at(s.lists - rsnet::OwnBuffers).bytes);
            for (const auto &b : s.binds) fine = fine && b.slot < rsnet::SLOTS && (b.kind != rsnet::Buffer || b.which < p.buffers.size() + 2) && (b.kind != rsnet::Texture || b.which < p.textures.size() + 6) &&
                (b.kind != rsnet::Const || b.which < p.consts.size()) && (b.kind != rsnet::Frame || b.which < p.frames.size());
            for (const auto &f : p.frames) fine = fine && f.jitter_fix + 8 <= int(f.start.size()) && f.motion_scale + 8 <= int(f.start.size()) && f.reset + 4 <= int(f.start.size());
            if (!fine) is(false, "a taken plan is whole");
        }
    }
    taken += both;
}
static void twist(id root, id at, void (^set)(id))
{
    for (id other in @[ @"", @"x", @"../x", @(-1), @0, @3, @1e18, @0.5, @[], @{}, NSNull.null, @[ @1, @2 ], @[ @"a", @"b", @"c" ], @{ @"file": @1 } ]) { set(other); one(root); }
    set(at);
    if ([at isKindOfClass:NSMutableDictionary.class]) for (id k in [at allKeys]) {
        id was = at[k];
        [at removeObjectForKey:k]; one(root);
        at[@"other"] = was; one(root); [at removeObjectForKey:@"other"];
        at[k] = was;
        twist(root, was, ^(id v) { at[k] = v; });
    } else if ([at isKindOfClass:NSMutableArray.class]) for (NSUInteger i = 0; i < [at count]; i++) {
        id was = at[i];
        [at removeObjectAtIndex:i]; one(root); [at insertObject:was atIndex:i];
        twist(root, was, ^(id v) { at[i] = v; });
    }
}

static Thing *texture(Chip *c, MTLPixelFormat f, NSUInteger w, NSUInteger h, NSString *label)
{
    Thing *t = [c newTextureWithDescriptor:[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:f width:w height:h mipmapped:NO]];
    t.usage = MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite; t.label = label; return t;
}
static bool has(const char *part) { return all().find(part) != std::string::npos; }
static void has_not(const char *part, const char *what) { is(!has(part), std::string(what) + ": " + all()); }
static void has_all(const char *part, const char *what) { is(has(part), std::string(what) + ": " + part + " is not in " + all()); }

int main(int argc, char **argv)
{
    @autoreleasepool {
        (void)argc;
        folder = @(argv[1]);
        unsetenv("WINMAC_REDSTONE_LINEAR");

        // The way each chip takes.
        make_folder();
        const struct { int family; const char *way; } chips[] = { { 7, "simd32" }, { 8, "simd32" }, { 9, "simd" }, { 10, "m5" }, { 11, "m5" } };
        for (const auto &x : chips) { RSNet *n = open(chip(x.family)); is(n && !strcmp(rs_way(n), x.way), rsnet::text("family %d takes %s, not %s (%s)", x.family, x.way, rs_way(n), why)); rs_close(n); }
        { RSNet *n = open(chip(6)); is(!n && why[0], "an older chip is refused"); }
        { Chip *c = chip(10); c->broken_check = 1; RSNet *n = open(c); is(n && !strcmp(rs_way(n), "simd"), "registers in another order: the next way"); rs_close(n); }
        { Chip *c = chip(10); c->broken_check = 1; RSNet *n = open(c, "m5"); is(!n && strstr(why, "registers"), "that way and no other was asked for"); }
        { RSNet *n = open(chip(10), "simd32"); is(n && !strcmp(rs_way(n), "simd32"), "a way that is asked for"); rs_close(n); }
        { RSNet *n = open(chip(9), "m5"); is(!n && why[0], "a way this chip cannot take"); n = open(chip(9), "none"); is(!n && strstr(why, "none"), "a way there is not"); }
        { Chip *c = chip(9); c->fails = 1; RSNet *n = open(c); is(!n && strstr(why, "graphics chip"), "the chip fails while the memory is prepared"); }
        { Chip *c = chip(9); RSNet *n = open(c); NSArray *s = [c->sources sortedArrayUsingSelector:@selector(compare:)];
          is(s.count == 2 && [s[0] isEqual:[NSString stringWithFormat:@"30001/%ld/%ld", (long)MTLMathModeSafe, (long)std::min(MTLMathFloatingPointFunctionsFast, MTLMathFloatingPointFunctionsPrecise)]] && ![s[0] isEqual:s[1]], "each source with its own language and functions, and only those of the way");
          for (const char *z : { "zero:scratch", "zero:lists", "zero:motion_now", "zero:motion_before", "zero:splat" }) has_all(z, "memory begins with 0");
          has_not("not-all-zero", "all of it"); rs_close(n); }

        // Broken folders.
        put(@"deep.metal", words(@"BROKEN")); finish();
        { RSNet *n = open(chip(10)); is(n && !strcmp(rs_way(n), "simd"), "a text that is not compiled: the next way"); rs_close(n); }
        put(@"net.metal", words(@"<layer_a>")); finish();
        refused("a program is missing in both ways", "layer_b");
        make_folder(); [words(@"<layer_a> <layer_b> ") writeToFile:[folder stringByAppendingPathComponent:@"deep.metal"] atomically:NO]; [words(@"") writeToFile:[folder stringByAppendingPathComponent:@"net.metal"] atomically:NO];
        refused("a file was changed", "deep.metal is not the file");
        make_folder(); [words([whole() stringByAppendingString:@" "]) writeToFile:[folder stringByAppendingPathComponent:@"plan.json"] atomically:NO];
        refused("the plan was changed", "plan.json is not the file");
        make_folder(); [NSFileManager.defaultManager removeItemAtPath:[folder stringByAppendingPathComponent:@"net.bin"] error:nil]; [NSFileManager.defaultManager removeItemAtPath:[folder stringByAppendingPathComponent:@"deep.bin"] error:nil];
        refused("the weights are gone", "net.bin is not there");
        make_folder(); put(@"net.bin", [NSMutableData dataWithLength:200]); put(@"deep.bin", [NSMutableData dataWithLength:200]); finish();
        refused("the weights are too short", "beyond the weights");
        make_folder(); [files removeObjectForKey:@"plan.json"]; finish();
        refused("a file without a sum", "no sum");
        make_folder(); [words(@"{\"v\":1,") writeToFile:[folder stringByAppendingPathComponent:@"redstone.json"] atomically:NO];
        refused("half a redstone.json", "redstone.json");
        [NSFileManager.defaultManager removeItemAtPath:[folder stringByAppendingPathComponent:@"redstone.json"] error:nil];
        refused("no redstone.json", "redstone.json");
        const struct { NSString *from, *to; const char *says; } wrongs[] = {
            { @"\"v\":2", @"\"v\":1", "version" }, { @"\"displays\"", @"\"display\"", "displays" }, { @"\"1920x1080\"", @"\"1920x1088\"", "no pictures of 1920x1080" }, { @"[1280,720]", @"[1280]", "clean" }, { @"\"file\":\"net.metal\"", @"\"file\":\"../net.metal\"", "out of the folder" }, { @"[80,45,1]", @"[80,45,0]", "step 1" }, { @"[128,1,1]", @"[128,16,1]", "too many threads" },
            { @"\"weights\",256", @"\"weights\",128", "wrong offset" }, { @"[\"lists\",12]", @"[\"lists\",24]", "its size is nowhere" }, { @"\"motion_before\"],[\"texture\",1,\"splat\"", @"\"nowhere\"],[\"texture\",1,\"splat\"", "no texture nowhere" },
            { @"[\"texture\",1,\"color\"]", @"[\"texture\",0,\"color\"]", "slot 0 twice" }, { @"\"reset\":4", @"\"reset\":6", "field reset" }, { @"\"reset\":4", @"\"resett\":4", "field resett" }, { @"\"first\"", @"\"never\"", "unknown when" },
            { @"RG32Uint", @"R64Uint", "format" }, { @"\"scratch\":1024", @"\"scratch\":999999999", "size" }, { @"\"swap\":[[\"motion_now\",\"motion_before\"]]", @"\"swap\":[[\"motion_now\",\"splat\"]]", "differ" }, { @"\"scratch\":1024", @"\"camera\":1024", "taken" },
            { @"\"std\":[3,1]", @"\"std\":[9,1]", "std" } };
        for (const auto &w : wrongs) { NSString *plan = [whole() stringByReplacingOccurrencesOfString:w.from withString:w.to]; is(![plan isEqual:whole()], std::string("the test changes the plan: ") + w.says); make_folder(plan); refused(std::string("a plan with ") + w.to.UTF8String, w.says); }
        id root = [NSJSONSerialization JSONObjectWithData:words(whole()) options:NSJSONReadingMutableContainers error:nil];
        for (id k in [root allKeys]) { id was = root[k]; twist(root, was, ^(id v) { root[k] = v; }); }
        for (NSUInteger n = 0; n < whole().length; n += 7) { rsnet::Plan p; std::string wrong; is(!rsnet::read_plan([words(whole()) subdataWithRange:NSMakeRange(0, n)], USUAL, p, wrong) && !wrong.empty(), "a plan that ends early"); }
        is(twisted > 5000 && taken < twisted / 5, rsnet::text("%d twisted plans, %d taken", twisted, taken));

        // Every size has a plan of its own, the texts learn it, and what the plan does not have is refused with a sentence.
        make_folder();
        { Chip *c = chip(9); RSNet *n = open(c); is(c->macros.count == 1 && [c->macros containsObject:@"RS_H=1080 RS_RH=720 RS_RW=1280 RS_W=1920"], rsnet::text("the texts are told the size: %s", [c->macros.allObjects componentsJoinedByString:@"; "].UTF8String)); is(rs_own_last(n), "our last step at the usual size"); rs_close(n); }
        { Chip *c = chip(9); RSNet *n = open(c, nullptr, { 2560, 1440, 1472, 828 }, MTLPixelFormatRGBA16Float); is(n && [c->macros containsObject:@"RS_H=1440 RS_PQ=1 RS_RH=828 RS_RW=1472 RS_W=2560"], "a larger size with PQ codes"); is(n && !rs_own_last(n) && n->textures[rsnet::OwnTextures].width == 85, "its own textures and none of our steps"); rs_close(n); }
        { RSNet *n = open(chip(9), nullptr, { 1920, 1080, 1472, 828 }); is(n && !rs_own_last(n), "rendered at another size: none of our steps either"); rs_close(n); }
        for (const RSSize x : { RSSize{ 1920, 1080, 960, 544 }, RSSize{ 1920, 1080, 992, 560 }, RSSize{ 1920, 1080, 1120, 624 } }) { RSNet *n = open(chip(10), nullptr, x); is(n && !rs_own_last(n), "rendered at less than usual: AMD's own last step"); rs_close(n); }
        const struct { RSSize size; const char *says; } sizes[] = { { { 3840, 2160, 1280, 720 }, "no pictures of 3840x2160" }, { { 1920, 1080, 1921, 1080 }, "out of 1921x1080" }, { { 1920, 1080, 1280, 1081 }, "out of 1280x1081" }, { { 1920, 1080, 639, 360 }, "out of 639x360" }, { { 1920, 1080, 640, 359 }, "out of 640x359" }, { { 0, 0, 0, 0 }, "no pictures of 0x0" } };
        for (const auto &x : sizes) { RSNet *n = open(chip(10), nullptr, x.size); is(!n && strstr(why, x.says), std::string("a size there is not: ") + x.says + ", but: " + (n ? "taken" : why)); rs_close(n); }
        for (const RSSize x : { RSSize{ 1920, 1080, 640, 360 }, RSSize{ 1920, 1080, 1920, 1080 } }) { RSNet *n = open(chip(10), nullptr, x); is(n, "a third and all of it"); rs_close(n); }

        // Which sizes there are, the plan says: a file of an older version has fewer of them, and a longer list needs no change here.
        {
            const auto shown = [](NSString *plan, std::string &wrong) { rsnet::Shown s; s.read(words(plan), wrong); return s; };
            std::string wrong;
            rsnet::Shown s = shown(whole(), wrong);
            is(wrong.empty() && s.said() == "1920x1080 and 2560x1440", "the sizes of the plan: " + s.said() + wrong);
            is(s.makes(1920, 1080, 1280, 720) && s.makes(1920, 1080, 640, 360) && s.makes(2560, 1440, 2560, 1440), "sizes that are in it");
            is(!s.makes(1920, 1200, 1280, 800) && !s.makes(1920, 1080, 639, 360) && !s.makes(1920, 1080, 1921, 1080) && !s.makes(1920, 1080, 1280, 359) && !s.makes(2560, 1080, 1720, 720), "and those that are not");
            s = shown(instead(whole(), @"\"2560x1440\"", @"\"1920x1200\""), wrong);
            is(wrong.empty() && s.said() == "1920x1080 and 1920x1200" && s.makes(1920, 1200, 1280, 800) && !s.makes(2560, 1440, 1280, 720), "another list, another answer: " + s.said());
            s = shown(@R"({"v":2,"displays":{"3840x2160":{},"3440x1440":{},"1920x1080":{},"2560x1080":{},"3840x1600":{},"1920x1200":{},"3456x2160":{},"2560x1600":{},"2560x1440":{}}})", wrong);
            is(wrong.empty() && s.said() == "1920x1080, 1920x1200, 2560x1080, 2560x1440, 2560x1600, 3440x1440, 3840x1600, 3456x2160 and 3840x2160", "the smallest first: " + s.said());
            const std::string no = s.refuses(5120, 2160, 2560, 1080);
            is(no.rfind("AMD Redstone's files on this Mac make no pictures of 5120x2160 out of 2560x1080, only of 1920x1080, ", 0) == 0 && no.size() < 512, "the size first, and the bridge has room for it: " + no);
            for (NSString *plan in @[ @"", @"[]", @"{\"v\":2}", @"{\"v\":2,\"displays\":{}}", @"{\"v\":1,\"displays\":{\"1920x1080\":{}}}", @"{\"v\":2,\"displays\":[\"1920x1080\"]}", @"{\"v\":2,\"displays\":{\"1920x1080p\":{}}}",
                                      @"{\"v\":2,\"displays\":{\"01920x1080\":{}}}", @"{\"v\":2,\"displays\":{\"0x1080\":{}}}", @"{\"v\":2,\"displays\":{\"9999x1080\":{}}}", @"{\"v\":2,\"displays\":{\"large\":{}}}" ]) {
                wrong.clear(); shown(plan, wrong);
                is(!wrong.empty(), std::string("no list of sizes, and that is said: ") + plan.UTF8String);
            }
        }

        // The steps of a few pictures in a row.
        make_folder();
        Chip *c = chip(9);
        RSNet *net = open(c);
        is(net, why);
        if (!net) return 1;
        Queue *queue = [Queue new]; queue.device = c;
        Thing *a = texture(c, MTLPixelFormatBGRA8Unorm, 1920, 1080, @"A"), *b = texture(c, MTLPixelFormatBGRA8Unorm, 1920, 1080, @"B"), *out = texture(c, MTLPixelFormatBGRA8Unorm, 1920, 1080, @"out");
        Thing *d = texture(c, MTLPixelFormatR32Float, 1280, 720, @"d"), *before = texture(c, MTLPixelFormatR32Float, 1280, 720, @"d-before"), *m = texture(c, MTLPixelFormatRG16Float, 1280, 720, @"m");
        Thing *camera = [c newBufferWithLength:208 options:MTLResourceStorageModeShared], *fence = [Thing new]; camera.label = @"cam"; fence.device = c;
        RSInput in = {}; RSFrame f = rs_frame();
        const auto go = [&](int want, const char *what) { told.clear(); Commands *cb = [queue commandBuffer]; const int got = rs_encode(net, (id<MTLCommandBuffer>)cb, &in, &f, why, sizeof why); is(got == want, rsnet::text("%s: %d, not %d (%s)", what, got, want, got < 0 ? why : "")); if (got >= 0) [cb commit]; };
        in.color = (id<MTLTexture>)a; in.depth = (id<MTLTexture>)d; in.motion = (id<MTLTexture>)m; in.output = (id<MTLTexture>)out; in.camera = (id<MTLBuffer>)camera; in.fence = (id<MTLFence>)fence;
        in.prelude = ^(id<MTLComputeCommandEncoder> e) { (void)e; tell("prelude"); };
        go(0, "the first picture begins a history");
        has_all("begin wait prelude | [dilate n0=0,0,7,0,3f800000,3f800000 t0=m t1=motion_now s0=nearest 80x45x1] [carry b0=cam+0 t0=motion_before t1=splat 8x4x1] [layer_a b0=weights+0 b1=scratch+0 b2=const+0 4x5x6]", "the first steps");
        has_all("[layer_b b0+256 1x2x3] [blend", "only what changes is said again");
        has_all("t1=A t7=out n1=5,1 s0=linear 240x135x1] signal end wait copy:A>last color signal end", "AMD's last step, a reset and a copy of the color");
        has_not("[own", "no step of ours without a history");
        in.color = (id<MTLTexture>)b; in.depth_before = (id<MTLTexture>)before;
        go(1, "the second one");
        has_all("t1=motion_before", "motion of the picture before is the one before now, without a copy");
        has_all("[own_begin b0=lists+0 grid8x1] [own_narrow t9=d-before grid60x34] | [own_end t7=out lists+12] signal end wait copy:B>last color", "our last step with its own barriers");
        has_not("[blend", "in place of AMD's");
        in.color_before = (id<MTLTexture>)b; in.color = (id<MTLTexture>)a; in.depth_before = nil;
        go(1, "without the depth before");
        has_all("t0=B t1=A t7=out n1=5,0", "AMD's last step with the color before that is handed over"); has_not("copy:", "no copy then"); has_not("[own", "none of ours");
        in.color_before = nil; go(0, "the color before is missing, and there is no copy");
        go(1, "now there is one"); has_all("t0=last color", "that copy");
        f.reset = true; in.depth_before = (id<MTLTexture>)before; go(0, "a cut"); has_not("[own", "a cut has no step of ours"); f.reset = false;
        f.frame = 7; go(1, "counted pictures"); f.frame = 8; go(1, "the next one"); f.frame = 10; go(0, "one was left out"); f.frame = 0;
        f.cancel_jitter = true; f.jitter[0] = 0.5f; go(1, "jitter"); has_all("[dilate_jitter n0=bf000000,0,7", "the jitter between two pictures, taken out"); f.cancel_jitter = false; f.jitter[0] = 0;
        in.camera = nil; in.depth_before = nil; go(1, "no camera buffer"); has_all("[carry n0=3f800000,0,0,0,0,3f800000", "the camera from its own numbers");

        // What is refused changes nothing.
        in.camera = (id<MTLBuffer>)camera;
        const unsigned history = net->history; id now = net->textures[rsnet::OwnTextures];
        const auto no = [&](const char *what) { go(-1, what); is(told.empty() && net->history == history && net->textures[rsnet::OwnTextures] == now && why[0], std::string(what) + " leaves everything as it was"); };
        in.output = in.color; no("output is the color"); in.output = (id<MTLTexture>)out;
        Thing *small = texture(c, MTLPixelFormatR32Float, 640, 360, @"small"); in.depth = (id<MTLTexture>)small; no("a small depth"); in.depth = (id<MTLTexture>)d;
        in.depth_before = (id<MTLTexture>)d; no("the depth twice"); in.depth_before = nil;
        camera.length = 100; no("a short camera"); camera.length = 144; in.depth_before = (id<MTLTexture>)before; no("too short for our step"); camera.length = 208; in.depth_before = nil;
        f.motion_scale[0] = 0; no("no scale"); f.motion_scale[0] = NAN; no("a scale that is no number"); f.motion_scale[0] = 1; f.jitter[1] = INFINITY; no("jitter without end"); f.jitter[1] = 0;
        in.camera = nil; f.up[1] = 3; no("a bent camera"); f.up[1] = 1; f.near_plane = 0; no("no near plane"); f.near_plane = 0.1f; in.camera = (id<MTLBuffer>)camera;
        { Queue *other = [Queue new]; other.device = c; Queue *was = queue; queue = other; no("another queue"); queue = was; }
        { told.clear(); Commands *cb = [queue commandBuffer]; cb.status = MTLCommandBufferStatusCommitted; is(rs_encode(net, (id<MTLCommandBuffer>)cb, &in, &f, why, sizeof why) == -1 && told.empty(), "a command buffer that is on its way"); }
        go(1, "and it goes on as before");
        rs_close(net);
        setenv("WINMAC_REDSTONE_LINEAR", "0", 1);
        net = open(c); is(net, why); queue = [Queue new]; queue.device = c; in.depth_before = nil;
        if (net) { go(0, "AMD's own way"); has_not("linear", "the nearest color"); }
        rs_close(net);

        // A larger size: its own groups, and the depth of the last picture changes nothing, for there is no last step of ours.
        net = open(c, nullptr, { 2560, 1440, 1280, 720 }); is(net, why); queue = [Queue new]; queue.device = c;
        if (net) {
            Thing *l = texture(c, MTLPixelFormatBGRA8Unorm, 2560, 1440, @"L"), *k = texture(c, MTLPixelFormatBGRA8Unorm, 2560, 1440, @"K"), *o = texture(c, MTLPixelFormatBGRA8Unorm, 2560, 1440, @"large");
            in.color = (id<MTLTexture>)l; in.color_before = nil; in.depth_before = nil; go(-1, "the output is still a small one"); in.output = (id<MTLTexture>)o;
            go(0, "the first large picture"); has_all("s0=nearest 107x60x1]", "groups of this size"); has_all("320x180x1]", "and AMD's last step");
            in.color = (id<MTLTexture>)k; in.color_before = (id<MTLTexture>)l; in.depth_before = (id<MTLTexture>)before; go(1, "the second one with the depth before");
            has_all("[blend", "AMD's last step all the same"); has_not("[own", "none of ours at this size");
        }
        rs_close(net);

        // The same in three acts, with the Neural Engine between them (rs_act).
        make_folder();
        make_below(three());
        unsetenv("WINMAC_REDSTONE_LINEAR");
        net = open(c); queue = [Queue new]; queue.device = c;
        const auto nets = [&](NSString *plan, const RSSurface *all, const char *says) {
            make_below(plan);
            const size_t programs = net->programs.size(), textures = net->textures.size();
            why[0] = 0;
            is(!rs_neural_open(net, folder, below(), all, why, sizeof why) && strstr(why, says) && !rs_neural(net) && net->programs.size() == programs && net->textures.size() == textures, std::string("acts with something wrong: ") + says + ", but: " + why);
        };
        if (net) {
            in = {}; f = rs_frame();
            in.color = (id<MTLTexture>)a; in.depth = (id<MTLTexture>)d; in.motion = (id<MTLTexture>)m; in.output = (id<MTLTexture>)out; in.camera = (id<MTLBuffer>)camera; in.fence = (id<MTLFence>)fence;
            in.prelude = ^(id<MTLComputeCommandEncoder> e) { (void)e; tell("prelude"); };
            rsnet::Turn turn;
            const auto act = [&](int n, int want, const char *what) { told.clear(); Queue *q = queue; if (n) { q = [Queue new]; q.device = c; } Commands *cb = [q commandBuffer]; why[0] = 0;
                const int got = rs_act(net, n, (id<MTLCommandBuffer>)cb, n ? nullptr : &in, n ? nullptr : &f, turn, why, sizeof why);
                is(got == want && (got >= 0 || (told.empty() && why[0])), rsnet::text("%s: %d, not %d (%s)", what, got, want, why)); };
            act(0, -1, "no acts before they are opened");
            const struct { NSString *from, *to; const char *says; } odd[] = {
                { @"\"v\":1", @"\"v\":2", "version" }, { @"[1920,1080]", @"[2560,1440]", "it is for 2560x1440" }, { @"\"of\":\"", @"\"of\":\"0", "another plan.json" }, { @"[64,48]", @"[64,49]", "neural_way is 64x48 and not 64x49" },
                { @"\"neural_shares\":[", @"\"neural_share\":[", "neural_shares" }, { @"neural.metal", @"../neural.metal", "out of the folder" }, { @"\"sources\":{\"neural\"", @"\"sources\":{\"net\"", "twice" },
                { @"\"neural\",\"kernel\":\"way\"", @"\"net\",\"kernel\":\"way\"", "does not have: way" }, { @"[\"texture\",1,\"color_before\"]", @"[\"texture\",1,\"motion_now\"]", "looks at the history" }, { @"kernel\":\"shares", @"kernel\":\"share", "share: not in" },
                { @"[\"texture\",0,\"neural_shares\"]", @"[\"texture\",0,\"neural_other\"]", "no texture neural_other" }, { @"\"kernel\":\"small_narrow\",\"any_width\":true", @"\"kernel\":\"small_narrow\"", "16 wide" } };
            for (const auto &o : odd) { NSString *plan = [three() stringByReplacingOccurrencesOfString:o.from withString:o.to]; is(![plan isEqual:three()], std::string("the test changes the acts: ") + o.says); nets(plan, fields, o.says); }
            RSSurface less[rsnet::SURFACES]; std::copy(fields, fields + rsnet::SURFACES, less); less[3].surface = nullptr;
            nets(three(), less, "does not take the memory of neural_shares");
            make_below(three()); [words(@"<way>") writeToFile:[below() stringByAppendingPathComponent:@"neural.metal"] atomically:NO];
            why[0] = 0; is(!rs_neural_open(net, folder, below(), fields, why, sizeof why) && strstr(why, "neural.metal is not the file"), std::string("a changed text: ") + why);
            why[0] = 0; is(!rs_neural_open(net, folder, @"/nowhere", fields, why, sizeof why) && strstr(why, "redstone.json"), std::string("no folder: ") + why);
            make_below(three()); [c->sources removeAllObjects];
            is(rs_neural_open(net, folder, below(), fields, why, sizeof why) && rs_neural(net) && c->sources.count == 1, std::string("the acts are opened, and only their own text is compiled: ") + why);
            is(!rs_neural_open(net, folder, below(), fields, why, sizeof why), "not twice");

            act(1, -1, "act 1 before act 0");
            act(0, 0, "the first picture begins a history");
            has_all("begin wait prelude | [dilate n0=0,0,7,0,3f800000,3f800000 t0=m t1=motion_now s0=nearest 80x45x1] [carry b0=cam+0 t0=motion_before t1=splat 8x4x1] [small_narrow b0=scratch+0 t0=neural_pictures 2x16x1] signal end", "act 0: what the plan has ahead of the networks, and nothing behind it");
            has_not("copy:", "the caller keeps the color"); act(1, -1, "nothing is shown of the first picture");
            in.color_before = (id<MTLTexture>)a; in.color = (id<MTLTexture>)b; in.depth_before = (id<MTLTexture>)before;
            act(0, 1, "the second one"); has_all("t1=motion_before", "the motion changed places");
            rsnet::Turn held = turn;
            act(2, -1, "act 2 before act 1");
            act(1, 1, "act 1"); is(all() == "begin [way t0=neural_way t1=splat 8x4x1] [warped b0=scratch+0 t0=neural_warped t1=A n1=5,0 4x68x1] end", "act 1 on another queue, without a fence: " + all());
            act(1, -1, "act 1 twice");
            in.color = in.color_before = nil;    // the turn holds what the picture began with
            act(2, 1, "act 2"); is(all() == "begin [shares b0=scratch+0 t0=neural_shares 4x68x1] [own_begin b0=lists+0 grid8x1] | [own_end t7=out lists+12] end", "act 2 with our last step: " + all());
            act(2, -1, "act 2 twice"); act(1, -1, "act 1 after it");
            in.color_before = (id<MTLTexture>)b; in.color = (id<MTLTexture>)a; in.depth_before = nil;
            act(0, 1, "the third one"); act(0, 1, "the fourth: the third was left out behind act 0, and the history goes on");
            has_all("t1=motion_before", "and its motion changed places too");
            { rsnet::Turn now = turn; turn = held; act(1, -1, "the turn of a picture from before"); turn = now; }
            act(1, 1, "act 1"); act(2, 1, "act 2"); has_all("[blend t0=B t1=A t7=out n1=5,0 s0=linear 240x135x1]", "AMD's last step without the depth before"); has_not("[own", "none of ours");
            act(0, 1, "the fifth"); { rsnet::Turn was = turn; go(1, "the sixth goes the usual way, on the same history"); has_all("[layer_a", "with the networks on the graphics chip"); turn = was; act(1, -1, "then the fifth is over"); }
            in.color_before = nil; act(0, 0, "without the color before a history begins"); is(!net->copy, "no memory for a color that the caller keeps");
            go(0, "the usual way keeps it itself"); act(0, 0, "which is not for the acts: they would read it after the next one wrote over it"); in.color_before = (id<MTLTexture>)b;
            { Queue *other = [Queue new]; other.device = c; Queue *was = queue; queue = other; act(0, -1, "act 0 on another queue"); queue = was; }
            act(0, 1, "act 0"); { told.clear(); Commands *cb = [queue commandBuffer]; cb.device = chip(9); is(rs_act(net, 1, (id<MTLCommandBuffer>)cb, nullptr, nullptr, turn, why, sizeof why) == -1 && told.empty(), "act 1 on another chip"); }
            act(3, -1, "a fourth act"); act(-1, -1, "one before the first");

            beside = net;
            const int before_acts = twisted; taken = 0;
            id acts = [NSJSONSerialization JSONObjectWithData:words(three()) options:NSJSONReadingMutableContainers error:nil];
            for (id k in [acts allKeys]) { id was = acts[k]; twist(acts, was, ^(id v) { acts[k] = v; }); }
            is(twisted - before_acts > 2000 && taken < (twisted - before_acts) / 5, rsnet::text("%d twisted acts, %d taken", twisted - before_acts, taken));
            beside = nullptr;
        } else is(false, why);
        rs_close(net);

        // Pictures at other times than the middle (redstone-times.h): the plan's own steps that move a picture to the middle, told another time, and then ours.
        {
            const auto hex = [](float v) { uint32_t u; memcpy(&u, &v, 4); return rsnet::text("%x", u); };
            const auto numbers = [](float part, uint32_t back) { NSMutableString *s = [NSMutableString new]; uint32_t v[16] = { 0, 0, 0, 0, 0, back, 0, 0, 0, 0, 1 }; memcpy(v + 4, &part, 4);
                for (size_t i = 0; i < sizeof v; i++) [s appendFormat:@"%02x", ((const uint8_t *)v)[i]]; return s; };
            NSString *const one = @R"({"at":"392 clear","source":"picture","kernel":"clear","groups":[80,45,1],"threads":[8,8,1],"bind":[["texture",0,"PLACE"]]},
                {"at":"392","source":"picture","kernel":"move","groups":[80,45,1],"threads":[8,8,1],"bind":[["const",0,"NUMBERS"],["texture",0,"FROM"],["texture",1,"DEEP"],["sampler",0,"nearest"],["texture",2,"PLACE"]]},)";
            // For M1 and M2 it goes through a buffer, and one more step takes it out of there.
            NSString *const four = @R"({"at":"392 clear","source":"picture","kernel":"clear32","groups":[80,45,1],"threads":[8,8,1],"bind":[["buffer",1,"lists"]]},
                {"at":"392 near","source":"picture","kernel":"near32","groups":[80,45,1],"threads":[8,8,1],"bind":[["const",0,"NUMBERS"],["texture",0,"FROM"],["texture",1,"DEEP"],["buffer",1,"lists"]]},
                {"at":"392 motion","source":"picture","kernel":"motion32","groups":[80,45,1],"threads":[8,8,1],"bind":[["const",0,"NUMBERS"],["texture",0,"FROM"],["texture",1,"DEEP"],["buffer",1,"lists"]]},
                {"at":"392 out","source":"picture","kernel":"out32","groups":[80,45,1],"threads":[8,8,1],"bind":[["buffer",1,"lists"],["texture",0,"PLACE"]]},)";
            const auto moves = [](NSString *form, NSString *place, NSString *with, NSString *from) { return instead(instead(instead(instead(form, @"PLACE", place), @"NUMBERS", with), @"FROM", from), @"DEEP", [from isEqual:@"motion_back"] ? @"depth_before" : @"depth_now"); };
            const auto all_moves = [&](NSString *form) { return [@[ moves(form, @"splat_now", @"splat_full", @"motion_now"), moves(form, @"splat_before", @"splat_back", @"motion_back"), moves(form, @"splat_now", @"splat_half", @"motion_now") ] componentsJoinedByString:@""]; };
            NSString *const third = @" {\"at\":\"3\",\"source\":";
            NSString *const wide = instead(instead(instead(SIZED, @"STEPS1", instead(steps(@"deep"), third, [all_moves(one) stringByAppendingString:third])), @"STEPS2", instead(steps(@"net"), third, [all_moves(one) stringByAppendingString:third])),
                                           @"STEPS3", instead(steps(@"net"), third, [all_moves(four) stringByAppendingString:third]));
            NSString *const pictures = @R"("splat":{"format":"RG32Uint","size":[64,36],"atomic":true},"motion_back":{"format":"RG16Float","size":[640,360]},"depth_now":{"format":"R32Float","size":[640,360]},"depth_before":{"format":"R32Float","size":[640,360]},"flow_before":{"format":"RG16Float","size":[240,135]},"flow_now":{"format":"RG16Float","size":[240,135]},
                "splat_before":{"format":"RG32Uint","size":[640,360],"atomic":true},"splat_now":{"format":"RG32Uint","size":[640,360],"atomic":true}})";
            NSString *const sizes = [NSString stringWithFormat:@"\"sizes\":\"0100000002000000\",\"splat_full\":\"%@\",\"splat_back\":\"%@\",\"splat_half\":\"%@\"", numbers(1, 0), numbers(0.5f, 1), numbers(0.5f, 0)];
            NSString *const small = @"\"motion_now\":{\"format\":\"RG16Float\",\"size\":[64,36]},\"motion_before\":{\"format\":\"RG16Float\",\"size\":[64,36]}";
            NSString *const wanted = instead(instead(instead(instead(instead(wide, small, instead(small, @"[64,36]", @"[640,360]")), @"\"swap\":[[\"motion_now\",\"motion_before\"]]", @"\"swap\":[[\"motion_now\",\"motion_before\"],[\"depth_now\",\"depth_before\"]]"), @"\"splat\":{\"format\":\"RG32Uint\",\"size\":[64,36],\"atomic\":true}}", pictures), @"\"sizes\":\"0100000002000000\"", sizes), @"\"scratch\":1024", @"\"scratch\":3151512");
            const auto folder_of = [&](NSString *display) {
                make_folder(instead(instead(PLAN, @"SIZED", display), @"LARGER", instead(instead(display, @"[640,360]", @"[853,480]"), @"\"scratch\":3151512", @"\"scratch\":4167384")));
                put(@"picture.metal", words(@"<dilate> <dilate_jitter> <carry> <blend> <own_begin> <own_narrow> <own_end> <clear> <move> <clear32> <near32> <motion32> <out32>")); finish();
            };
            std::string wrong;
            net = open(c); is(net && !rsnet::times_open(net, wrong) && wrong == "the plan names its pictures otherwise", "a plan without what it needs: " + wrong); rs_close(net);
            const struct { NSString *from, *to; const char *says; } odd[] = {
                { @"\"scratch\":3151512", @"\"scratch\":3151511", "keeps its shares elsewhere" }, { @"[640,360]", @"[640,361]", "moves pictures otherwise" }, { numbers(0.5f, 0), numbers(0.25f, 0), "does not move a picture to the middle" },
                { @"[\"const\",0,\"splat_half\"]", @"[\"const\",0,\"splat_full\"]", "no steps that move a picture" }, { @"[\"texture\",2,\"splat_before\"]", @"[\"texture\",2,\"splat\"]", "moves a picture elsewhere" },
                { @"\"kernel\":\"clear\",\"groups\":[80,45,1],\"threads\":[8,8,1],\"bind\":[[\"texture\",0,\"splat_before\"]]", @"\"kernel\":\"clear\",\"groups\":[80,45,1],\"threads\":[8,8,1],\"bind\":[[\"texture\",0,\"splat\"]]", "does not empty the place" },
                { @"[\"const\",0,\"splat_half\"],", @"[\"const\",0,\"splat_half\"],[\"const\",5,\"sizes\"],", "by more numbers" },
                { @"\"motion_back\":{\"format\":\"RG16Float\",\"size\":[640,360]}", @"\"motion_back\":{\"format\":\"RG16Float\",\"size\":[320,180]}", "keeps motion and depth at another size" },
                { @"{\"format\":\"R32Float\",\"size\":[640,360]}", @"{\"format\":\"R32Float\",\"size\":[320,180]}", "keeps motion and depth at another size" },
                { @"[\"texture\",0,\"motion_back\"]", @"[\"texture\",0,\"motion_now\"]", "by another motion" }, { @"[\"texture\",1,\"depth_before\"]", @"[\"texture\",1,\"depth_now\"]", "by another motion" } };
            for (const auto &o : odd) {
                is(![instead(wanted, o.from, o.to) isEqual:wanted], std::string("the test changes the plan: ") + o.says);
                folder_of(instead(wanted, o.from, o.to)); net = open(c); wrong.clear();
                is(net && !rsnet::times_open(net, wrong) && wrong.find(o.says) != std::string::npos, std::string("a plan that does it otherwise: ") + o.says + ", but: " + wrong + why); rs_close(net);
            }
            folder_of(wanted);
            Thing *const other = texture(c, MTLPixelFormatBGRA8Unorm, 1920, 1080, @"other");
            const struct { const char *way; RSSize size; MTLPixelFormat format; const char *macros; } cases[] = { { "simd", USUAL, MTLPixelFormatBGRA8Unorm, "RS_H=1080 RS_W=1920" }, { "simd32", USUAL, MTLPixelFormatBGRA8Unorm, "RS_H=1080 RS_W=1920" },
                { "m5", USUAL, MTLPixelFormatRGBA16Float, "RS_H=1080 RS_PQ=1 RS_W=1920" }, { "simd", { 2560, 1440, 1280, 720 }, MTLPixelFormatBGRA8Unorm, "RS_H=1440 RS_W=2560" } };
            for (const auto &one_case : cases) {
                const char *const way = one_case.way;
                const unsigned w = one_case.size.shown_w, h = one_case.size.shown_h;
                const float unit = h / 1080.0f;
                const std::string what_for = rsnet::text("%s %ux%u: ", way, w, h);
                Chip *const c = chip(strcmp(way, "m5") ? 9 : 10);
                Thing *d = texture(c, MTLPixelFormatR32Float, 1280, 720, @"d"), *m = texture(c, MTLPixelFormatRG16Float, 1280, 720, @"m"), *camera = [c newBufferWithLength:rsnet::CAMERA_BYTES options:MTLResourceStorageModeShared], *fence = [Thing new];
                camera.label = @"cam"; fence.device = c;
                Thing *seen_by = camera;
                Thing *a = texture(c, one_case.format, w, h, @"A"), *b = texture(c, one_case.format, w, h, @"B"), *out = texture(c, one_case.format, w, h, @"out"), *other = texture(c, one_case.format, w, h, @"other"),
                      *less = texture(c, one_case.format, 1280, 720, @"less");
                in = {}; f = rs_frame(); queue = [Queue new]; queue.device = c;
                in.depth = (id<MTLTexture>)d; in.motion = (id<MTLTexture>)m; in.output = (id<MTLTexture>)out; in.camera = (id<MTLBuffer>)camera; in.fence = (id<MTLFence>)fence;
                net = open(c, way, one_case.size, one_case.format); is(net, what_for + why); if (!net) break;
                [c->macros removeAllObjects];
                const std::shared_ptr<rsnet::Times> times = rsnet::times_open(net, wrong);
                is(times && [c->macros containsObject:@(one_case.macros)], what_for + "the step is made for this size and format: " + wrong);
                if (!times) { rs_close(net); break; }
                for (int side = 0; side < 2; side++) is(times->moved[side].usage & MTLTextureUsageShaderAtomic, what_for + "a moved picture is written like the plan's own, by atomics");
                const auto at = [&](float t, Thing *to, bool want, const char *what, Thing *middle) { told.clear(); Commands *cb = [queue commandBuffer]; const char *no = ""; const bool got = rsnet::times_put(net, *times, (id<MTLCommandBuffer>)cb, t, (id<MTLTexture>)a,
                    (id<MTLTexture>)b, (id<MTLTexture>)middle, (id<MTLTexture>)to, (id<MTLBuffer>)seen_by, (id<MTLFence>)fence, no); is(got == want && (got || (told.empty() && no[0])), what_for + rsnet::text("%s: %d (%s)", what, got, no)); };
                in.color_before = nil; in.color = (id<MTLTexture>)a; at(0.25f, other, false, "before there is any picture", out);
                go(0, "the first picture"); at(0.25f, other, false, "and with one alone there is none between", out); at(0.25f, other, false, "nor without the networks", nil);
                in.color_before = (id<MTLTexture>)a; in.color = (id<MTLTexture>)b; go(1, "the second one");
                const bool turned = has("t1=motion_before");                                                    // where this picture's motion and depth went
                const std::string its = turned ? "t0=motion_before t1=depth_before" : "t0=motion_now t1=depth_now", last = turned ? "t0=motion_back t1=depth_now" : "t0=motion_back t1=depth_before";
                const std::string before_it = turned ? "now" : "before", its_own = turned ? "before" : "now";      // the picture before's motion and depth have changed places as well
                // ours: by how near it all is at that time (rb_depths), and not in the picture it comes from
                const auto moved = [&](float t, bool ours) {
                    const std::string part[2] = { hex(t) + ",1", hex(1 - t) + ",0" }, near[2] = { "t0=way back t1=near before", "t0=motion_" + its_own + " t1=near now" }, from[2] = { ours ? near[0] : last, ours ? near[1] : its }, place[2] = { "before, at another time", "now, at another time" };
                    std::string s;
                    for (int side = 0; side < 2; side++) {
                        const std::string n = " n0=0,0,0,0," + part[side] + " " + from[side];
                        s += (side ? " " : "") + (strcmp(way, "simd32") ? "[clear t0=" + place[side] + " 80x45x1] [move" + n + " s0=nearest t2=" + place[side] + " 80x45x1]" :
                            "[clear32 b1=lists+0 80x45x1] [near32" + n + " b1=lists+0 80x45x1] [motion32" + n + " b1=lists+0 80x45x1] [out32 b1=lists+0 t0=" + place[side] + " 80x45x1]");
                    }
                    return s;
                };
                const auto three_of = [&](float t) { return hex(t) + "," + hex(1.5f * unit) + "," + hex(0.65f) + "," + hex(unit); };
                const auto numbers_of = [&](float t) { return " n0=" + three_of(t) + rsnet::text(" grid%ux%u] signal end", w, h); };
                const auto depths = [&](float t, const std::string &by) { return "[rb_depths t0=motion_" + before_it + " t1=depth_" + before_it + " t2=motion_" + its_own + " t3=depth_" + its_own +
                    " t4=motion_back t5=near before t6=near now t7=way back " + by + " n1=" + three_of(t) + rsnet::text(" grid%ux%u] ", w / 3, h / 3); };
                const std::string cam = "b0=cam+0", first_with = " [rb_first t0=A t1=B t2=depth_" + before_it + " t3=depth_" + its_own + " t4=way back t5=motion_" + its_own + " t8=before, at another time t9=now, at another time t10=other";
                for (const float t : { 0.25f, 0.75f }) {
                    at(t, other, true, "with the picture in the middle", out);
                    is(all() == rsnet::text("begin wait [rb_shares b0=scratch+0 t0=shares grid%ux%u] ", (w + 15) / 16 * 4, (h + 15) / 16 * 4) + (t < 0.5f ? depths(t, cam) : "") + moved(t, t < 0.5f) + " [rb_between t0=A t1=B t2=flow_before t3=flow_now t4=splat_before t5=splat_now t6=out t7=shares "
                        "t8=before, at another time t9=now, at another time t10=other" + numbers_of(t), what_for + "all of it, in this order: " + all());
                    at(t, other, true, "without the networks", nil);
                    is(all() == "begin wait " + depths(t, cam) + moved(t, true) + first_with + numbers_of(t), what_for + "nothing of the networks in it: " + all());
                }
                // Nobody knows the camera: one at rest, and a share of 0 that says so.
                seen_by = nil; at(0.25f, other, true, "without a camera", nil);
                is(has(depths(0.25f, "n0=3f800000,0,0,0,0,3f800000").c_str()), what_for + "a camera at rest: " + all());
                bool rest = longest.size() == rsnet::CAMERA_BYTES / 4;
                for (size_t i = 0; i < longest.size(); i++) rest = rest && longest[i] == ((i < 32 && i % 16 % 5 == 0) || (i >= 36 && i < 52 && (i - 36) % 5 == 0) ? 1.0f : 0.0f);
                is(rest, what_for + "all of its numbers: at rest there, back and before that, and nobody agrees");
                Thing *const few = [c newBufferWithLength:208 options:MTLResourceStorageModeShared]; seen_by = few; at(0.25f, other, false, "a camera without its share", nil); seen_by = camera;
                for (const float t : { 0.0f, 1.0f, -1.0f, NAN, INFINITY }) for (Thing *middle : { out, (Thing *)nil }) at(t, other, false, "no time between two pictures", middle);
                at(0.25f, out, false, "into the picture in the middle", out); at(0.25f, a, false, "into a real one", out); at(0.25f, b, false, "into the other real one", nil); at(0.25f, less, false, "into a smaller one", out); at(0.25f, other, false, "out of a smaller one", less);
                { told.clear(); Commands *cb = [queue commandBuffer]; cb.status = MTLCommandBufferStatusCommitted; const char *no = "";
                  is(!rsnet::times_put(net, *times, (id<MTLCommandBuffer>)cb, 0.25f, (id<MTLTexture>)a, (id<MTLTexture>)b, (id<MTLTexture>)out, (id<MTLTexture>)other, nil, nil, no) && told.empty(), "a command buffer that is on its way"); }
                f.reset = 1; go(0, "a cut"); at(0.25f, other, false, "nothing lies between two scenes", out); at(0.25f, other, false, "without the networks neither", nil);
                f.reset = 0; go(1, "the picture behind it"); at(0.25f, other, true, "has one between again", out);
                rs_close(net);
            }

            // The side that the bridge calls: redstone-glue.h and redstone-between.h.
            setenv("WINMAC_REDSTONE_ROOT", folder.UTF8String, 1); unsetenv("WINMAC_REDSTONE_NEURAL");
            why[0] = 0; is(redstone_there((id<MTLDevice>)c, why, sizeof why), std::string("the folder is there: ") + why);
            const auto until = [](int (^there_yet)(void)) { int got = 0; for (int i = 0; i < 10000 && !(got = there_yet()); i++) usleep(1000); return got; };
            const MTLPixelFormat usual = MTLPixelFormatBGRA8Unorm;
            is(rb_ready(usual, 1920, 1080) == 0, "nothing is ready before there is a net");
            is(until(^{ return redstone_ready(usual, 1920, 1080, 1280, 720, why, sizeof why); }) == 1, std::string("the net is made in the background: ") + why);
            is(rb_ready(usual, 2560, 1440) == 0 && rb_ready(MTLPixelFormatRGBA16Float, 1920, 1080) == 0 && made->timed == 0, "another size or format does not begin it");
            const auto make = [&](id<MTLTexture> now, id<MTLTexture> before, int reset, int want, const char *what) { struct redstone_picture r = {}; r.now = now; r.before = before; r.depth = (id<MTLTexture>)d; r.motion = (id<MTLTexture>)m; r.out = (id<MTLTexture>)out;
                r.fence = (id<MTLFence>)fence; r.fov = 50; r.reset = reset; r.take = redstone_take_args(1280, 720, 1, 1, 0.1f, 1000, 1); told.clear(); const int got = redstone_make((id<MTLCommandBuffer>)[queue commandBuffer], &r, why, sizeof why);
                is(got == want, rsnet::text("%s: %d (%s)", what, got, why)); };
            const auto between = [&](struct redstone_ahead *way, bool first, int want, const char *what) { told.clear(); id<MTLCommandBuffer> cb = (id<MTLCommandBuffer>)[queue commandBuffer];
                const int got = first ? rb_first(cb, way, 0.25f, (id<MTLTexture>)a, (id<MTLTexture>)b, (id<MTLTexture>)other, (id<MTLFence>)fence) : rb_make(cb, way, 0.25f, (id<MTLTexture>)a, (id<MTLTexture>)b, (id<MTLTexture>)out, (id<MTLTexture>)other, (id<MTLFence>)fence);
                is(got == want && told.empty() == !want && (!want || has(first ? "[rb_first" : "[rb_between")), std::string(what) + ": " + all()); };
            queue = [Queue new]; queue.device = c;
            make((id<MTLTexture>)a, nil, 1, 0, "the first picture"); make((id<MTLTexture>)b, (id<MTLTexture>)a, 0, 1, "the second one");
            between(nullptr, false, 0, "the step is not made yet");
            is(rb_ready(usual, 1920, 1080) == 0 && until(^{ return rb_ready(usual, 1920, 1080); }) == 1, "the first question has it made in the background");
            between(nullptr, false, 1, "the chip's own way"); between(nullptr, true, 1, "the chip's own way, without the networks");
            {
                struct redstone_ahead on_its_way { made, {} };
                on_its_way.turn.number = made->net->turns; on_its_way.turn.next = 1;
                between(&on_its_way, false, 0, "the picture in the middle is still to be made"); between(&on_its_way, true, 1, "the one without the networks does not wait for it");
                on_its_way.turn.next = rsnet::ACTS; between(&on_its_way, false, 1, "behind the last act");
                on_its_way.turn.number--; between(&on_its_way, false, 0, "of a picture from before"); between(&on_its_way, true, 0, "nor that without the networks");
            }
            const auto had = made->times; made->timed = 0; made->net->plan.textures.clear();
            is(until(^{ return rb_ready(usual, 1920, 1080); }) == -1, "a plan that it cannot use is a no for good"); between(nullptr, false, 0, "and then nothing is put in");
            made->times = had;
        }

        // The camera's numbers: there and back again is nothing, and a step sideways moves what is near.
        RSFrame x = rs_frame(), y = rs_frame();
        const float turn = 0.1f; y.right[0] = cosf(turn); y.right[2] = -sinf(turn); y.forward[0] = sinf(turn); y.forward[2] = cosf(turn); y.position[0] = 0.5f;
        float there[16], back[16], both[16];
        is(rsnet::carry(there, &x, &y, 16 / 9.0) && rsnet::carry(back, &y, &x, 16 / 9.0), "two cameras");
        for (int i = 0; i < 4; i++) for (int j = 0; j < 4; j++) { both[4 * i + j] = 0; for (int k = 0; k < 4; k++) both[4 * i + j] += back[4 * k + j] * there[4 * i + k]; }
        for (int i = 0; i < 16; i++) is(fabsf(both[i] / both[15] - (i % 5 == 0)) < 1e-4f, rsnet::text("there and back: %d is %f", i, both[i] / both[15]));
        y = rs_frame(); y.position[0] = 1; rsnet::carry(there, &x, &y, 1);
        is(fabsf(there[8] + 1 / tanf(0.5f * x.fov_y) / 0.1f) < 1e-3f && there[0] == 1 && there[15] == 1, rsnet::text("a step to the right: %f", there[8]));

        // Only a 1 asks for the Neural Engine, and a 2 for it however fast the title is.
        for (const char *word : { (const char *)nullptr, "", "0", "yes", "1", "2", "12" }) {
            if (word) setenv("WINMAC_REDSTONE_NEURAL", word, 1); else unsetenv("WINMAC_REDSTONE_NEURAL");
            is(redstone_neural_asked() == (!word ? 0 : !strcmp(word, "1") ? 1 : !strcmp(word, "2") ? 2 : 0), rsnet::text("the switch at %s", word ? word : "nothing"));
        }

        // The Neural Engine's library: who opens it waits as long as it says and no longer, and who lets go of it does not wait at all. Either may be the title itself.
        {
            void *const engine = dlopen(argv[2], RTLD_NOW | RTLD_LOCAL);
            const auto answer = reinterpret_cast<void (*)(int)>(dlsym(engine, "answer"));
            const auto closed = reinterpret_cast<int (*)()>(dlsym(engine, "closed"));
            const auto since = [](CFAbsoluteTime t) { return CFAbsoluteTimeGetCurrent() - t; };
            const auto open = [&](const char *library, const char *folder, double seconds, std::string &said) { said.clear(); return rsengine::opened(library, folder, 1920, 1080, false, seconds, said); };
            std::string said;
            auto one = open(argv[2], "/there", 10, said);
            unsigned w = 0, h = 0;
            is(one && *one && !one->surface(2, w, h) && w == 12 && h == 7 && one->first(said) && !one->second(said) && said == "network 1", "the library is opened, and answers: " + said);
            CFAbsoluteTime t = CFAbsoluteTimeGetCurrent();
            one = nullptr;
            is(since(t) < 1 && closed() == 0, "who lets go of it does not wait until it is closed");
            t = CFAbsoluteTimeGetCurrent();
            is(!open(argv[2], "/never", 0.3, said) && said.find("Core ML did not open it within") == 0 && since(t) >= 0.3 && since(t) < 5, "no answer has an end: " + said);
            is(!open(argv[2], "/no", 10, said) && said == "a made-up reason", "a no and its reason: " + said);
            is(!open("/nowhere/redstone-engine.dylib", "/there", 10, said) && said.find("its library is not there") == 0, "no library: " + said);
            is(!open(nullptr, "/there", 10, said) && said == "its library is not there: no path", "no path: " + said);
            answer(1);
            for (t = CFAbsoluteTimeGetCurrent(); closed() < 2 && since(t) < 10;) usleep(1000);
            is(closed() == 2, rsnet::text("both are closed in the end, the one that came too late as well: %d", closed()));
        }
        printf(bad ? "redstone-net: %d of %d wrong\n" : "redstone-net: ok (%2$d checks, %3$d twisted plans)\n", bad, checked, twisted);
    }
    return bad != 0;
}
MM
/usr/bin/clang++ -arch arm64 -std=c++20 -mmacosx-version-min=15.0 -O1 -g -fobjc-arc -fsanitize=address,undefined -fno-sanitize-recover=undefined -Wall -Wextra -Wno-format -I"$here" "$work/test.mm" -framework Foundation -framework Metal -o "$work/test"
/usr/bin/clang -arch arm64 -mmacosx-version-min=15.0 -O1 -dynamiclib "$work/engine.c" -o "$work/redstone-engine.dylib"
mkdir "$work/folder"
# Opening it is behind that switch. That file needs a graphics chip, so it is only read here.
for line in 'static const bool asked = redstone_neural_asked();' 'if (good && neural_asked()) open_engine(*fresh);' 'if (!neural_asked()) return 0;' 'with.takes = tested_takes(files);' 'tested[@"paced"]'; do
    [ "$(grep -cF "$line" "$here/redstone-glue.h")" = 1 ] || { echo "not so: redstone-glue.h: $line"; exit 1; }
done
[ "$(grep -c 'open_engine(\|rsengine::opened(' "$here/redstone-glue.h")" = 3 ] || { echo "not so: redstone-glue.h opens the library in another place"; exit 1; }
"$work/test" "$work/folder" "$work/redstone-engine.dylib" 2> "$work/said" || { head -40 "$work/said"; exit 1; }
# The stand-ins do not compile anything: our own step's text is done here, for a picture of each kind.
if xcrun -sdk macosx -f metal > /dev/null 2>&1; then
    sed -n '/R"METAL(/,/)METAL"/p' "$here/redstone-times.h" | sed '1d;$d' > "$work/times.metal"
    [ "$(grep -c '^kernel void rb_' "$work/times.metal")" = 4 ] || { echo "not so: the text of redstone-times.h"; exit 1; }
    for more in "" -DRS_PQ=1; do
        xcrun -sdk macosx metal -Wall -Werror -fmetal-math-mode=relaxed -DRS_W=1920 -DRS_H=1080 $more -c -o "$work/times.air" "$work/times.metal" || exit 1
    done
fi
