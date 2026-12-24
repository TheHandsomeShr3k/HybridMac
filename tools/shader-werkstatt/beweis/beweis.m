// SPDX-License-Identifier: GPL-3.0-or-later
// beweis.m: shows on THIS Mac's graphics chip that the arithmetic our shader optimizers rely on really holds here.
// Only small calculations written for this purpose. No shader of any game is read, contained or run.
//
//   beweis zeros        how each operation treats zero signs, tiny numbers and NaN (2 x 2^20 random triples per kernel)
//   beweis short        the short forms of "is it NaN", "is it tiny", "tiny becomes zero", for all 2^32 numbers
//   beweis reciprocal   the short form of 1/x against the CPU, for all 2^32 numbers
//
// Output: one JSON object per kernel. Every GPU job is short (it grows step by step, about 10 ms), with a pause after it;
// a job above 200 ms or an error ends the program.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <math.h>
#include <unistd.h>

static NSString *const KERNELS = @R"MSL(
#include <metal_stdlib>
using namespace metal;
static uint B(float x) { return as_type<uint>(x); }
static float F(uint x) { return as_type<float>(x); }
constant float TINY = as_type<float>(0x00800000u);          // smallest normal number
static bool tiny(float x) { return fast::fabs(x) < TINY; }
static float flush(float x) { return tiny(x) ? F(B(x) & 0x80000000u) : x; }

// ---- zeros: A = the careful form, C = the short form. Counts per kind of difference ----
static uint mix(uint x) { x ^= x >> 16; x *= 0x7feb352du; x ^= x >> 15; x *= 0x846ca68bu; x ^= x >> 16; return x; }
static float number(uint s) {                                // zeros, tiny numbers, infinities, NaN, border cases, ordinary numbers
    uint r = mix(s), k = mix(s ^ 0x9e3779b9u) % 16, v = r & 0x80000000u;
    if (k < 4) return F(v);
    if (k < 7) return F(v | (r & 0x007fffffu));
    if (k == 7) return F(v | 0x7f800000u);
    if (k == 8) return F(0x7fc00000u | (r & 0x803fffffu));
    if (k == 9) return F(v | 0x00800000u | (r & 0x01ffffffu));
    if (k < 12) return F(r);
    return (float(r) / 4294967296.0f - 0.5f) * exp2(float(int(mix(s + 7) % 40) - 20));
}
// 0 equal, 1 sign of a real zero, 2 tiny instead of zero, 3 new NaN, 4 NaN gone, 5 anything else
static int kind(float x, float y) {
    uint a = B(x), b = B(y);
    if (a == b) return 0;
    bool na = (a & 0x7fffffffu) > 0x7f800000u, nb = (b & 0x7fffffffu) > 0x7f800000u;
    if (na && nb) return 0;
    if (nb) return 3;
    if (na) return 4;
    if (((a | b) & 0x7fffffffu) == 0) return 1;
    if ((a & 0x7f800000u) == 0 && (b & 0x7f800000u) == 0) return 2;
    return 5;
}
#define ZEROS(name, A, C) kernel void zeros_##name(device atomic_uint *z [[buffer(0)]], constant uint &seed [[buffer(1)]], \
        constant float &c [[buffer(2)]], uint i [[thread_position_in_grid]]) { \
    float a = number(i*3u + seed*0x10001u), b = number(i*3u + 1u + seed*0x10001u), d = number(i*3u + 2u + seed*0x10001u); \
    (void)b; (void)c; (void)d; atomic_fetch_add_explicit(&z[kind(A, C)], 1, memory_order_relaxed); }
static float amax(float a, float b) { float r = fast::fmax(a, b); r = tiny(F(B(a) | B(b))) ? F(B(a) & B(b)) : r; return flush(r); }
static float amin(float a, float b) { float r = fast::fmin(a, b); r = tiny(F(B(a) | B(b))) ? F(B(a) | B(b)) : r; return flush(r); }
ZEROS(max_ab, amax(a, b), fast::fmax(a, b))
ZEROS(max_ba, amax(a, b), fast::fmax(b, a))
ZEROS(min_ab, amin(a, b), fast::fmin(a, b))
ZEROS(min_ba, amin(a, b), fast::fmin(b, a))
ZEROS(max_a_0, amax(a, 0.0f), fast::fmax(a, 0.0f))
ZEROS(max_0_a, amax(0.0f, a), fast::fmax(0.0f, a))
ZEROS(max_a_1, amax(a, 0.5f), fast::fmax(a, 0.5f))
ZEROS(min_a_1, amin(a, 1.0f), fast::fmin(a, 1.0f))
ZEROS(min_a_0, amin(a, 0.0f), fast::fmin(a, 0.0f))
// a tiny number against a zero of the same sign: does the reader compute the same?
#define T(name, X) ZEROS(name, ({ float x = flush(a); X; }), ({ float x = a; X; }))
#define YES(q) select(0.0f, 1.0f, q)
T(w_plus, x + b) T(w_minus, b - x) T(w_times, x * b) T(w_fma, fma(x, b, d)) T(w_fmac, fma(b, d, x)) T(w_div, x / b) T(w_rdiv, b / x)
T(w_lt, YES(x < b)) T(w_gt, YES(x > b)) T(w_le, YES(x <= b)) T(w_ge, YES(x >= b)) T(w_eq, YES(x == b)) T(w_ne, YES(x != b))
T(w_gt0, YES(x > 0.0f)) T(w_ne0, YES(x != 0.0f)) T(w_sqrt, fast::sqrt(x)) T(w_rsqrt, fast::rsqrt(x)) T(w_exp2, fast::exp2(x))
T(w_log2, fast::log2(x)) T(w_sin, fast::sin(x)) T(w_cos, fast::cos(x)) T(w_floor, fast::floor(x)) T(w_ceil, fast::ceil(x))
T(w_fract, fast::fract(x)) T(w_int, float(int(x))) T(w_uint, float(uint(x))) T(w_half, float(half(x))) T(w_sat, fast::saturate(x))
T(w_abs, fast::fabs(x)) T(w_max, fast::fmax(x, b)) T(w_min, fast::fmin(x, b)) T(w_maxc, fast::fmax(x, 0.25f))
T(w_minc, fast::fmin(x, 0.25f)) T(w_rint, fast::rint(x)) T(w_trunc, fast::trunc(x))
// +0 against -0
#define S(name, X) ZEROS(name, ({ float x = tiny(a) ? 0.0f : a; X; }), ({ float x = tiny(a) ? -0.0f : a; X; }))
S(v_plus, x + b) S(v_minus, b - x) S(v_lt, YES(x < b)) S(v_gt, YES(x > b)) S(v_le, YES(x <= b)) S(v_ge, YES(x >= b)) S(v_eq, YES(x == b))
S(v_exp2, fast::exp2(x)) S(v_log2, fast::log2(x)) S(v_cos, fast::cos(x)) S(v_int, float(int(x))) S(v_uint, float(uint(x)))
S(v_sat, fast::saturate(x)) S(v_abs, fast::fabs(x)) S(v_maxc, fast::fmax(x, 0.25f)) S(v_minc, fast::fmin(x, 0.25f))
S(v_fmaplus, fma(x, b, 0.0f)) S(v_fract, fast::fract(x))
// is a NaN swallowed?
#define N(name, X) ZEROS(name, ({ float x = isnan(a) ? 0.0f : a; X; }), ({ float x = a; X; }))
N(n_sat, fast::saturate(x)) N(n_maxc, fast::fmax(x, 0.25f)) N(n_max0, fast::fmax(x, 0.0f)) N(n_cmax, fast::fmax(0.25f, x))
N(n_0max, fast::fmax(0.0f, x)) N(n_maxd, fast::fmax(x, c)) N(n_dmax, fast::fmax(c, x)) N(n_clamp, fast::clamp(x, 0.0f, 1.0f))
N(n_lt, YES(x > 0.25f)) N(n_int, float(int(x))) N(n_uint, float(uint(x)))
// "zero times anything is zero" without its own test
#define LEGACY(a, b) ((tiny(a) || tiny(b)) ? 0.0f : a * b)
ZEROS(s_mul, fast::saturate(LEGACY(a, b)), fast::saturate(fma(a, b, 0.0f)))
ZEROS(s_max, fast::fmax(LEGACY(a, b), 0.125f), fast::fmax(fma(a, b, 0.0f), 0.125f))
ZEROS(s_max0, fast::fmax(LEGACY(a, b), 0.0f), fast::fmax(fma(a, b, 0.0f), 0.0f))
ZEROS(s_maxc, fast::fmax(c, LEGACY(a, b)), fast::fmax(c, fma(a, b, 0.0f)))
ZEROS(k_const, tiny(a) ? 0.0f : a * 3.7f, fma(a, 3.7f, 0.0f))
ZEROS(k_constn, tiny(a) ? 0.0f : a * -0.021f, fma(a, -0.021f, 0.0f))
ZEROS(k_square, tiny(a) ? 0.0f : a * a, a * a)
ZEROS(k_one, tiny(a) ? 0.0f : a * 1.0f, fma(a, 1.0f, 0.0f))
ZEROS(k_huge, tiny(a) ? 0.0f : a * -1e30f, fma(a, -1e30f, 0.0f))
ZEROS(k_small, tiny(a) ? 0.0f : a * -1e-30f, fma(a, -1e-30f, 0.0f))
ZEROS(p_exact, LEGACY(a, b), ({ float m = fma(a, b, 0.0f); (m != m) ? 0.0f : m; }))
ZEROS(p_sum, (tiny(a) || tiny(b)) ? 0.75f : 0.75f - a * b, ({ float r = 0.75f - a * b; (r != r) ? 0.75f : r; }))

// ---- short: every one of the 2^32 numbers. The constants come out of a pointer's top byte (always 0), as in irknapp.py ----
static void count(device atomic_uint *z, uint x, uint a, uint b, bool any_nan) {
    bool na = (a & 0x7fffffffu) > 0x7f800000u, nb = (b & 0x7fffffffu) > 0x7f800000u;
    if (any_nan && na && nb) return;
    if (a != b && atomic_fetch_add_explicit(&z[0], 1, memory_order_relaxed) == 0) atomic_store_explicit(&z[1], x, memory_order_relaxed);
}
#define SHORT(name, A, C, any_nan) kernel void short_##name(device atomic_uint *z [[buffer(0)]], constant uint &base [[buffer(1)]], \
        constant float *k [[buffer(2)]], uint i [[thread_position_in_grid]]) { \
    uint bits = base + i; float x = F(bits); uint top = uint(reinterpret_cast<ulong>(k) >> 56); \
    const float INFP = F(0x7f800000u | top), ONE = F(0x3f800000u | top); (void)INFP; (void)ONE; count(z, bits, A, C, any_nan); }
SHORT(nan_raw, isnan(x) ? 0u : bits, x <= INFP ? bits : 0u, false)
SHORT(nan_result, B(isnan(x * 1.5f) ? 0.0f : x * 1.5f), B(x * 1.5f <= INFP ? x * 1.5f : 0.0f), false)
SHORT(tiny_abs, uint(fabs(x) < TINY), uint(x == 0.0f), false)
SHORT(tiny_ge, uint(x >= TINY), uint(x > 0.0f), false)
SHORT(tiny_lt, uint(x < TINY), uint(x <= 0.0f), false)
SHORT(tiny_le, uint(x <= -TINY), uint(x < 0.0f), false)
SHORT(tiny_gt, uint(x > -TINY), uint(x >= 0.0f), false)
SHORT(one_raw, fabs(x) < TINY ? (bits & 0x80000000u) : bits, B(x * ONE), true)
SHORT(one_result, fabs(x * 1.5f) < TINY ? (B(x * 1.5f) & 0x80000000u) : B(x * 1.5f), B(x * 1.5f * ONE), false)

// ---- reciprocal: results go to the CPU, which compares. Never the strict and the fast form in one kernel: the compiler would merge them ----
#define RECIP(name, ...) kernel void reciprocal_##name(device uint *A [[buffer(0)]], constant uint &base [[buffer(1)]], \
        constant float *k [[buffer(2)]], uint i [[thread_position_in_grid]]) { \
    float x = F(base + i); const float INFP = F(0x7f800000u | uint(reinterpret_cast<ulong>(k) >> 56)); (void)INFP; __VA_ARGS__ }
RECIP(strict, A[i] = B(1.0f / x);)
RECIP(step, float r = fast::divide(1.0f, x); float e = fma(-x, r, 1.0f); float s = fma(r, e, r); A[i] = B(s <= INFP ? s : r);)
)MSL";

static id<MTLDevice> dev;
static id<MTLCommandQueue> queue;
static int bits;            // threads per job, as a power of two; grows while jobs stay short
static double longest;

static float asf(uint32_t u) { float f; memcpy(&f, &u, 4); return f; }
static uint32_t asu(float f) { uint32_t u; memcpy(&u, &f, 4); return u; }
static uint32_t flushed(uint32_t u) {       // as the GPU reads and writes numbers: tiny ones are zeros, one kind of NaN
    uint32_t m = u & 0x7fffffffu;
    return m < 0x00800000u ? u & 0x80000000u : m > 0x7f800000u ? 0x7fc00000u : u;
}

static void run(id<MTLComputePipelineState> p, id<MTLBuffer> out, const void *base, id<MTLBuffer> k, float c, uint32_t threads) {
    id<MTLCommandBuffer> cb = [queue commandBuffer];
    id<MTLComputeCommandEncoder> e = [cb computeCommandEncoder];
    [e setComputePipelineState:p];
    [e setBuffer:out offset:0 atIndex:0];
    [e setBytes:base length:4 atIndex:1];
    if (k) [e setBuffer:k offset:0 atIndex:2]; else [e setBytes:&c length:4 atIndex:2];
    [e dispatchThreads:MTLSizeMake(threads, 1, 1) threadsPerThreadgroup:MTLSizeMake(64, 1, 1)];
    [e endEncoding];
    [cb commit];
    [cb waitUntilCompleted];
    double ms = (cb.GPUEndTime - cb.GPUStartTime) * 1e3;
    if (cb.error || ms > 200) {
        printf("{\"error\":\"%s\"}\n", cb.error ? "the graphics chip reported an error" : "a job took too long");
        exit(4);
    }
    if (ms > longest) longest = ms;
    if (ms < 5 && bits < 24) bits++;
    if (ms > 40 && bits > 16) bits--;
    usleep(20000);
}

int main(int argc, char **argv) {
    @autoreleasepool {
        NSString *what = argc > 1 ? @(argv[1]) : @"";
        if (![@[ @"zeros", @"short", @"reciprocal" ] containsObject:what]) { fprintf(stderr, "beweis zeros|short|reciprocal\n"); return 2; }
        dev = MTLCreateSystemDefaultDevice();
        NSError *err = nil;
        MTLCompileOptions *o = [MTLCompileOptions new];
        o.mathMode = MTLMathModeSafe;
        id<MTLLibrary> lib = [dev newLibraryWithSource:KERNELS options:o error:&err];
        if (!lib) { printf("{\"error\":\"the test kernels do not compile\"}\n"); fprintf(stderr, "%s\n", err.localizedDescription.UTF8String); return 3; }
        queue = [dev newCommandQueue];
        id<MTLBuffer> k = [dev newBufferWithLength:4096 options:0];
        for (NSString *name in [lib.functionNames sortedArrayUsingSelector:@selector(compare:)]) {
            if (![name hasPrefix:[what stringByAppendingString:@"_"]]) continue;
            id<MTLComputePipelineState> p = [dev newComputePipelineStateWithFunction:[lib newFunctionWithName:name] error:&err];
            if (!p) { printf("{\"error\":\"%s has no pipeline\"}\n", name.UTF8String); return 3; }
            const char *n = name.UTF8String + what.length + 1;
            longest = 0;
            if ([what isEqual:@"zeros"]) {
                id<MTLBuffer> z = [dev newBufferWithLength:64 options:0];
                memset(z.contents, 0, 64);
                for (uint32_t seed = 1; seed <= 2; seed++) run(p, z, &seed, nil, 0.3f, 1u << 20);
                const uint32_t *w = z.contents;
                printf("{\"proof\":\"zeros\",\"kernel\":\"%s\",\"counts\":[%u,%u,%u,%u,%u,%u],\"longest_ms\":%.1f}\n", n, w[0], w[1], w[2], w[3], w[4], w[5], longest);
            } else {
                BOOL recip = [what isEqual:@"reciprocal"];
                bits = 18;
                id<MTLBuffer> z = [dev newBufferWithLength:recip ? 4ull << 24 : 64 options:0];
                if (!recip) memset(z.contents, 0, 64);
                __block _Atomic uint64_t wrong = 0;
                uint64_t done = 0;
                while (done < 1ull << 32) @autoreleasepool {
                    uint32_t base = (uint32_t)done, threads = 1u << bits;
                    while (done + threads > 1ull << 32) threads >>= 1;
                    run(p, z, &base, k, 0, threads);
                    if (recip) {
                        const uint32_t *r = z.contents;
                        uint32_t part = threads / 16;
                        dispatch_apply(16, DISPATCH_APPLY_AUTO, ^(size_t t) {
                            uint64_t w = 0;
                            for (uint32_t i = (uint32_t)t * part; i < (t + 1) * part; i++)
                                w += flushed(r[i]) != flushed(asu(1.0f / asf(flushed(base + i)))) || (r[i] & 0x7fffffffu) - 1u < 0x007fffffu;
                            wrong += w;
                        });
                    }
                    done += threads;
                }
                const uint32_t *w = z.contents;
                printf("{\"proof\":\"%s\",\"kernel\":\"%s\",\"checked\":%llu,\"different\":%llu,\"longest_ms\":%.1f}\n",
                       what.UTF8String, n, done, recip ? (uint64_t)wrong : (uint64_t)w[0], longest);
            }
            fflush(stdout);
        }
    }
    return 0;
}
