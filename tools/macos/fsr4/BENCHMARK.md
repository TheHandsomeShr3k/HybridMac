# Isolated MetalFX and FSR 4.1.2 timing

Run these commands from the WinMac repository root on an idle Mac with the
[prepared FSR 4.1.2 Lite runtime](README.md). The first invocation compiles
and links without submitting GPU work. The second runs the windowless test.

```sh
sh tools/macos/fsr4/bench.sh --build-only
sh tools/macos/fsr4/bench.sh
```

Record other workloads, thermal state, power mode and the OS version. Keep
display load, power and cooling consistent across runs. Reject runs with
unrelated GPU activity or large differences between the first and last
blocks. The probe checks for serious thermal pressure at block boundaries.
It cannot establish that the GPU is idle or isolate unrelated work.

## Workload and timing

The x86_64 process uses one Metal queue and one in-flight frame. A calls
MetalFX Temporal directly. B calls the native INT8 MPP path through
`winmac_fsr4_encode_frame`. Both consume the same uploaded 1280×720 linear
color, reversed Z, signed motion, exposure and jitter. Both write to the
same private 1920×1080 RGBA16Float destination. The synthetic input cycles
through eight projected samples with a moving foreground and a stationary
textured background. Frame generation, game rendering and display are absent.

Both implementations receive an untimed first submission. The test then
executes A1, B1, B2, A2. Each block resets temporal history, runs warmups
and measures the same frame sequence. Per-block and pooled numbers are
linearly interpolated p50/p95 in milliseconds. Each method contributes 128
timed samples by default.

| Field | Interval |
| --- | --- |
| `cpu_encode` | Host wall time to allocate a command buffer, bind inputs and encode |
| `cpu_submit` | Host wall time inside the commit call |
| `gpu` | Command buffer GPU end timestamp minus GPU start timestamp |
| `wall` | Start of CPU encoding through command completion, including waits |

The intervals overlap. Adding them double-counts work. Host intervals can
include preemption. GPU timestamps describe the submitted command buffer
and may omit work on another accelerator. Inspect end-to-end wall time too.
These serialized timings cannot predict an application's frame rate.

The probe poisons the output before each measured section and checks the
last readback of each block for finite, non-flat RGB. It also checks the
synthetic gradient. Blits, readback checks, clip loading and initial setup
are outside the sample intervals. A refused FSR frame, failed command,
missing GPU interval or invalid readback invalidates the run. Only accept
results with the final `PASS` line. The checks do not compare image quality.

Both probes ad hoc sign only their temporary executables and request
synchronous MetalFX initialization to match the Wine launcher. Check the
log for Neural Engine errors even after a valid GPU readback. A different
execution path can change MetalFX's timings substantially.

## Controls

| Environment variable | Default | Accepted values |
| --- | --- | --- |
| `WINMAC_BENCH_WARMUP` | 12 | 4–256 per block |
| `WINMAC_BENCH_FRAMES` | 64 | 20–1024 measured frames per block |
| `WINMAC_BENCH_RAW` | 0 | 1 appends per-frame CSV before the PASS line |
| `WINMAC_FSR4_ROOT` | `$HOME/Library/Application Support/fsr4-native-macos` | Absolute local path |

## Optional local clip

```sh
WINMAC_BENCH_RAW=1 sh tools/macos/fsr4/bench.sh "/absolute/local/clip"
```

Supply 2–16 consecutive input frames outside the repository. No frame
capture, upload or conversion tool is invoked. Use little-endian, tightly
packed rows from the top left. All samples must be finite. For frame zero
provide these files, then use prefixes `1.`, `2.` and so forth.

| File | 1280×720 data |
| --- | --- |
| `0.color.rgba16f` | Four linear binary16 channels before temporal filtering and overlays |
| `0.depth.r32f` | One binary32 channel from 0 far to 1 near |
| `0.motion.rg16f` | Two signed binary16 channels in render pixels, previous minus current position with positive Y down, excluding jitter |

The text file `frames.txt` contains one whitespace-separated row per frame
in the order `jitterX jitterY preExposure exposure`. Jitter is the actual
projection offset in input pixels, each component between −1 and 1. Both
exposure values must be positive. The final value is encoded as binary16.
An example for a two-frame sequence with unit exposure follows.

```text
-0.25 0.25 1 1
0.25 -0.25 1 1
```

A clip wrap resets history for both methods. Those reset submissions are
excluded from the samples. Short clips exercise correspondingly short
histories. Use comparable scene content and clip lengths between experiments.
