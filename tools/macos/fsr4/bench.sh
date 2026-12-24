#!/bin/sh
# Windowless, explicit GPU microbenchmark. Run --build-only for a CPU-only check.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
if [ "$#" -gt 1 ] || { [ "$#" -eq 1 ] && [ "$1" != --build-only ] && [ ! -d "$1" ]; }; then
    echo 'Usage: sh bench.sh [--build-only | /path/to/frames]' >&2
    exit 2
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export WINMAC_FSR4_ROOT="${WINMAC_FSR4_ROOT:-$HOME/Library/Application Support/fsr4-native-macos}"
export WINMAC_FSR4=412
sh "$here/build.sh" "$WINMAC_FSR4_ROOT" "$tmp/adapter.o"
/usr/bin/clang++ -arch x86_64 -std=c++17 -fobjc-arc -mmacosx-version-min=26.0 -O2 \
    -Wall -Wextra -I"$tmp" -framework Foundation -framework Metal -framework MetalFX \
    "$tmp/adapter.o" -x objective-c++ - -o "$tmp/bench" <<'BENCH'
#include "winmac_fsr4.h"
#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>

namespace {
constexpr int W=1280, H=720, OW=1920, OH=1080;
constexpr size_t pixels=W*H, rowBytes=OW*8, outputBytes=rowBytes*OH;
using Half = _Float16;
using Clock = std::chrono::steady_clock;

void require(bool ok, const std::string &message) {
    if (!ok) throw std::runtime_error(message);
}

int setting(const char *name, int def, int lo, int hi) {
    const char *s = getenv(name);
    if (!s) return def;
    char *end = nullptr;
    long n = strtol(s, &end, 10);
    require(s != end && !*end && n >= lo && n <= hi, std::string("invalid ") + name);
    return int(n);
}

struct Frame {
    id<MTLTexture> color, depth, motion, exposure;
    float jx=0, jy=0, pre=1;
};

struct Timing {
    double encode, submit, gpu, wall;
};

struct Harness {
    id<MTLDevice> device;
    id<MTLCommandQueue> queue;
    id<MTLFXTemporalScaler> scaler;
    id<MTLTexture> output;
    id<MTLBuffer> staging;
    std::vector<Frame> frames;
    bool local=false;
};

id<MTLTexture> texture(id<MTLDevice> d, MTLPixelFormat fmt, int width, int height,
                       MTLTextureUsage usage, MTLStorageMode storage) {
    auto td = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:fmt width:width height:height mipmapped:NO];
    td.usage = usage;
    td.storageMode = storage;
    auto t = [d newTextureWithDescriptor:td];
    require(t != nil, "texture allocation failed");
    return t;
}

template<class T>
void readRaw(const std::string &path, std::vector<T> &values) {
    std::ifstream in(path, std::ios::binary | std::ios::ate);
    auto bytes = std::streamsize(values.size()*sizeof(T));
    require(in && in.tellg() == bytes, "missing or incorrectly sized input " + path);
    in.seekg(0);
    require(bool(in.read(reinterpret_cast<char *>(values.data()), bytes)), "short input " + path);
    for (auto v : values)
        if (!std::isfinite(float(v))) throw std::runtime_error("non-finite sample in " + path);
}

// Periodic camera jitter and a translating foreground. The movement vectors
// omit projection jitter and point back to the corresponding previous pixel.
void synth(int i, Frame &f, std::vector<Half> &color, std::vector<float> &depth,
           std::vector<Half> &motion) {
    constexpr float shifts[] = {0, 3, 5, 3, 0, -3, -5, -3};
    constexpr float xs[] = {0,-.25f,.25f,-.375f,.125f,-.125f,.375f,-.4375f};
    constexpr float ys[] = {-1,1,-7,-1,5,-5,1,7};
    f.jx=xs[i]; f.jy=ys[i]/18.f;
    float shift=shifts[i], vx=shifts[(i+7)%8]-shift;
    for (int y=0; y<H; ++y) for (int x=0; x<W; ++x) {
        size_t k=size_t(y)*W+x;
        float px=x+.5f+f.jx, py=y+.5f+f.jy;
        float u=px-W*.5f-shift, v=py-H*.5f;
        bool front=u*u+v*v < 158.f*158.f;
        float base=px/W, detail=((int(px)/9 ^ int(py)/9)&1) ? .035f : -.035f;
        float stripe=(int(u+v+400.f)/4)&1 ? .75f : .2f;
        color[4*k]   = front ? stripe : .1f + .78f*base + detail;
        color[4*k+1] = front ? .25f : .18f + py/H*.55f;
        color[4*k+2] = front ? .6f : .8f - .6f*base;
        color[4*k+3] = 1;
        depth[k] = front ? .8f : .2f;
        motion[2*k] = front ? vx : 0;
        motion[2*k+1] = 0;
    }
}

void prepare(Harness &h, const char *folder) {
    h.device=MTLCreateSystemDefaultDevice();
    require(h.device && [MTLFXTemporalScalerDescriptor supportsDevice:h.device], "MetalFX Temporal unsupported");
    h.queue=[h.device newCommandQueue];
    require(h.queue != nil, "no Metal queue");
    auto md=[MTLFXTemporalScalerDescriptor new];
    md.colorTextureFormat=MTLPixelFormatRGBA16Float;
    md.depthTextureFormat=MTLPixelFormatR32Float;
    md.motionTextureFormat=MTLPixelFormatRG16Float;
    md.outputTextureFormat=MTLPixelFormatRGBA16Float;
    md.inputWidth=W; md.inputHeight=H;
    md.outputWidth=OW; md.outputHeight=OH;
    md.autoExposureEnabled=NO;
    md.requiresSynchronousInitialization=YES;
    h.scaler=[md newTemporalScalerWithDevice:h.device];
    require(h.scaler != nil, "cannot create native MetalFX Temporal scaler");
    h.output=texture(h.device, md.outputTextureFormat, OW, OH,
        h.scaler.outputTextureUsage | MTLTextureUsageShaderWrite | MTLTextureUsageShaderRead, MTLStorageModePrivate);
    h.staging=[h.device newBufferWithLength:outputBytes options:MTLResourceStorageModeShared];
    require(h.staging != nil, "cannot allocate output readback");

    h.local=folder != nullptr;
    std::ifstream meta;
    if (folder) {
        meta.open(std::string(folder)+"/frames.txt");
        require(bool(meta), "missing frames.txt");
    }
    std::vector<Half> color(pixels*4), motion(pixels*2);
    std::vector<float> depth(pixels);
    for (int i=0;; ++i) {
        Frame f;
        float ev=1;
        if (folder) {
            std::string line;
            if (!std::getline(meta,line)) break;
            require(i < 16, "local clip exceeds 16 frames");
            std::istringstream row(line);
            std::string extra;
            require((row >> f.jx >> f.jy >> f.pre >> ev) && !(row >> extra) &&
                std::abs(f.jx)<=1 && std::abs(f.jy)<=1 && std::isfinite(f.pre) && f.pre>0 &&
                ev>0 && ev<=65504 && Half(ev)>0, "invalid frames.txt row " + std::to_string(i+1));
            const auto base=std::string(folder)+"/"+std::to_string(i);
            readRaw(base+".color.rgba16f",color);
            readRaw(base+".depth.r32f",depth);
            readRaw(base+".motion.rg16f",motion);
            for (float z : depth)
                if (z<0 || z>1) throw std::runtime_error("depth outside reversed-Z interval");
        } else {
            if (i==8) break;
            synth(i,f,color,depth,motion);
        }
        // Upload once. Each method reads the exact same immutable textures.
        auto upload = [&](MTLPixelFormat fmt, MTLTextureUsage usage, void *data, size_t stride) {
            auto t=texture(h.device,fmt,W,H,usage | MTLTextureUsageShaderRead,MTLStorageModeShared);
            [t replaceRegion:MTLRegionMake2D(0,0,W,H) mipmapLevel:0 withBytes:data bytesPerRow:stride];
            return t;
        };
        f.color=upload(md.colorTextureFormat,h.scaler.colorTextureUsage,color.data(),W*8);
        f.depth=upload(md.depthTextureFormat,h.scaler.depthTextureUsage,depth.data(),W*4);
        f.motion=upload(md.motionTextureFormat,h.scaler.motionTextureUsage,motion.data(),W*4);
        f.exposure=texture(h.device,MTLPixelFormatR16Float,1,1,MTLTextureUsageShaderRead,MTLStorageModeShared);
        Half exposure=ev;
        [f.exposure replaceRegion:MTLRegionMake2D(0,0,1,1) mipmapLevel:0 withBytes:&exposure bytesPerRow:2];
        h.frames.push_back(f);
    }
    require(h.frames.size()>=2, "need at least two consecutive frames");
}

void finish(id<MTLCommandBuffer> cb) {
    [cb waitUntilCompleted];
    if (cb.status != MTLCommandBufferStatusCompleted)
        throw std::runtime_error(cb.error ? cb.error.localizedDescription.UTF8String : "Metal command failed");
}

// Poison the output before the measured section, then read the finished image
// after it. Neither blit contributes to the timing samples.
void outputCheck(Harness &h, bool before) {
    auto cb=[h.queue commandBuffer];
    auto blit=[cb blitCommandEncoder];
    require(blit != nil, "readback blit unavailable");
    MTLOrigin origin=MTLOriginMake(0,0,0);
    MTLSize extent=MTLSizeMake(OW,OH,1);
    if (before) {
        [blit fillBuffer:h.staging range:NSMakeRange(0,outputBytes) value:255];
        [blit copyFromBuffer:h.staging sourceOffset:0 sourceBytesPerRow:rowBytes
             sourceBytesPerImage:outputBytes sourceSize:extent toTexture:h.output
             destinationSlice:0 destinationLevel:0 destinationOrigin:origin];
    } else {
        [blit copyFromTexture:h.output sourceSlice:0 sourceLevel:0 sourceOrigin:origin
             sourceSize:extent toBuffer:h.staging destinationOffset:0
             destinationBytesPerRow:rowBytes destinationBytesPerImage:outputBytes];
    }
    [blit endEncoding];
    [cb commit];
    finish(cb);
    if (before) return;
    auto p=static_cast<const Half *>(h.staging.contents);
    float low=INFINITY, high=-INFINITY;
    for (size_t i=0;i<OW*OH*4;i+=4) {
        for (size_t c=0;c<3;c++) {
            float v=float(p[i+c]);
            if (!std::isfinite(v)) throw std::runtime_error("non-finite RGB readback");
            low=std::min(low,v); high=std::max(high,v);
        }
    }
    require(high-low>1e-4f, "flat or empty output");
    if (!h.local) {
        float left=float(p[4*((OH/2)*OW+OW/8)]);
        float right=float(p[4*((OH/2)*OW+7*OW/8)]);
        require(right-left>.3f, "synthetic gradient missing");
    }
}

double ms(Clock::time_point start, Clock::time_point end) {
    return std::chrono::duration<double,std::milli>(end-start).count();
}

Timing run(Harness &h, bool fsr, const Frame &f, bool reset) {
    @autoreleasepool {
        auto start=Clock::now();
        auto cb=[h.queue commandBuffer];
        if (!cb) throw std::runtime_error("no command buffer");
        if (fsr) {
            WinMacFSR4Frame in={};
            in.owner=&h;
            in.color=f.color; in.depth=f.depth; in.motion=f.motion;
            in.exposure=f.exposure; in.output=h.output;
            in.inWidth=W; in.inHeight=H; in.outWidth=OW; in.outHeight=OH;
            in.jitterX=f.jx; in.jitterY=f.jy;
            in.mvScaleX=in.mvScaleY=1;
            in.preExposure=f.pre;
            in.reset=reset;
            in.depthReversed=1;
            if (!winmac_fsr4_encode_frame(cb,&in))
                throw std::runtime_error("FSR 4 refused the frame, comparison cancelled");
        } else {
            auto s=h.scaler;
            s.inputContentWidth=W; s.inputContentHeight=H;
            s.colorTexture=f.color; s.depthTexture=f.depth; s.motionTexture=f.motion;
            s.exposureTexture=f.exposure; s.outputTexture=h.output;
            s.jitterOffsetX=f.jx; s.jitterOffsetY=f.jy;
            s.motionVectorScaleX=s.motionVectorScaleY=1;
            s.preExposure=f.pre;
            s.reset=reset;
            s.depthReversed=YES;
            [s encodeToCommandBuffer:cb];
        }
        auto encoded=Clock::now();
        [cb commit];
        auto committed=Clock::now();
        finish(cb);
        auto end=Clock::now();
        double begin=cb.GPUStartTime, done=cb.GPUEndTime;
        require(std::isfinite(begin) && std::isfinite(done) && begin>0 && done>begin,
                "Metal reported no valid GPU interval");
        return {ms(start,encoded),ms(encoded,committed),1000*(done-begin),ms(start,end)};
    }
}

const char *name(bool fsr) { return fsr ? "FSR4.1.2-Lite" : "MetalFX-Temporal"; }

void checkState() {
    auto info=[NSProcessInfo processInfo];
    require(info.thermalState < NSProcessInfoThermalStateSerious, "thermal pressure too high");
}

std::vector<Timing> measure(Harness &h, bool fsr, int warmup, int count) {
    checkState();
    if (fsr) winmac_fsr4_invalidate();
    const int size=int(h.frames.size());
    std::vector<Timing> samples;
    samples.reserve(count);
    for (int i=0; i<warmup; ++i)
        run(h,fsr,h.frames[i%size],i==0 || (h.local && i%size==0));
    outputCheck(h,true);
    for (int i=warmup; int(samples.size())<count; ++i) {
        // The procedural clip loops continuously. Real clips may have a cut
        // on wrap. Replay that reset on both paths and omit it from samples.
        bool reset=h.local && i%size==0;
        auto t=run(h,fsr,h.frames[i%size],reset);
        if (!reset) samples.push_back(t);
    }
    outputCheck(h,false);
    checkState();
    return samples;
}

void report(const char *block, bool fsr, const std::vector<Timing> &samples) {
    printf("%s %-16s n=%zu",block,name(fsr),samples.size());
    auto pair = [&](const char *key, double Timing::*field) {
        std::vector<double> sorted;
        for (auto &t : samples) sorted.push_back(t.*field);
        std::sort(sorted.begin(),sorted.end());
        auto q = [&](double p) {
            double pos=p*(sorted.size()-1);
            size_t i=size_t(pos);
            return sorted[i]+(pos-i)*(sorted[std::min(i+1,sorted.size()-1)]-sorted[i]);
        };
        printf(" %s=%.4f/%.4f",key,q(.50),q(.95));
    };
    pair("cpu_encode",&Timing::encode);
    pair("cpu_submit",&Timing::submit);
    pair("gpu",&Timing::gpu);
    pair("wall",&Timing::wall);
    putchar('\n');
}

void benchmark(const char *folder) {
    int warmup=setting("WINMAC_BENCH_WARMUP",12,4,256);
    int count=setting("WINMAC_BENCH_FRAMES",64,20,1024);
    int raw=setting("WINMAC_BENCH_RAW",0,0,1);
    checkState();
    Harness h;
    prepare(h,folder);
    auto info=[NSProcessInfo processInfo];
    printf("device=%s system=%s x86_64 thermal=%ld low_power=%d\n",
           h.device.name.UTF8String,info.operatingSystemVersionString.UTF8String,
           (long)info.thermalState,(int)info.lowPowerModeEnabled);
    printf("1280x720 -> 1920x1080 clip=%s frames=%zu warmup=%d samples_per_block=%d\n",
           h.local ? "local" : "synthetic",h.frames.size(),warmup,count);
    fflush(stdout);
    // Warm both implementations before starting the counterbalanced run.
    run(h,false,h.frames[0],true);
    run(h,true,h.frames[0],true);
    constexpr bool order[]={false,true,true,false};
    const char *labels[]={"A1","B1","B2","A2"};
    std::vector<Timing> blocks[4], totals[2];
    for (int b=0;b<4;b++) {
        blocks[b]=measure(h,order[b],warmup,count);
        auto &all=totals[order[b]];
        all.insert(all.end(),blocks[b].begin(),blocks[b].end());
    }
    puts("milliseconds p50/p95 per submitted frame, serial execution");
    for (int b=0;b<4;b++) report(labels[b],order[b],blocks[b]);
    report("A ",false,totals[0]);
    report("B ",true,totals[1]);
    if (raw) {
        puts("block,index,cpu_encode_ms,cpu_submit_ms,gpu_ms,wall_ms");
        for (int b=0;b<4;b++) for (int i=0;i<count;i++) {
            auto t=blocks[b][i];
            printf("%s,%d,%.7f,%.7f,%.7f,%.7f\n",labels[b],i,t.encode,t.submit,t.gpu,t.wall);
        }
    }
    puts("PASS - isolated scaler timings only. No game FPS or visual equivalence inferred.");
}
} // namespace

int main(int argc, char **argv) {
    @autoreleasepool {
        @try {
            try {
                benchmark(argc==2 ? argv[1] : nullptr);
                return 0;
            } catch (const std::exception &e) {
                fprintf(stderr,"benchmark invalid: %s\n",e.what());
                return 1;
            }
        } @catch (NSException *e) {
            fprintf(stderr,"Metal exception: %s\n",e.reason.UTF8String);
            return 1;
        }
    }
}
BENCH
# Match the launcher's signed x86_64 process. An unsigned probe can fail
# Neural Engine initialization while still returning a usable GPU fallback.
/usr/bin/codesign --force --sign - "$tmp/bench"
/usr/bin/codesign --verify "$tmp/bench"
if [ "${1:-}" = --build-only ]; then
    echo 'Compiled benchmark for x86_64. GPU run skipped.'
    exit 0
fi
"$tmp/bench" "$@"
