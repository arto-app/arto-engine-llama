# arto-engine-llama

A prototype of an [Arto](https://github.com/arto-app/Arto) extension that
runs GGUF models with llama.cpp, for the Built-in lens destination: PLaMo
translation and local chat models, out of Arto's own executable.

This is a prototype made to measure a design before it is built for real.
Nothing here is released.

## What it is for

Arto v0.51.0 runs its Built-in lenses in the app itself: llama.cpp with
Metal on Apple silicon, a WebAssembly build elsewhere. The engine here is
the same inference, moved into an executable of its own that Arto starts
when a lens needs it and talks to over its standard streams, the way it
talks to a driver. Arto keeps what is not inference: splitting Markdown into
texts and putting the answers back, the saved answers, the model's download
and its checks, and the preferences.

## The protocol

JSON-RPC 2.0 in LSP's framing, as Arto's drivers speak it: Arto writes to
the engine's standard input and reads its standard output, and standard
output carries nothing else. Requests may overlap, and are answered in the
order they finish.

| Message | From | What it carries |
| --- | --- | --- |
| `initialize` (request) | Arto | `{"protocolVersion": 1, "device": "auto" \| "cpu"}`; `device` may be left out and is `auto`. Answered with the engine's `name`, `version` and `backend` (`metal`, `vulkan`, `cpu`: the device it will load the model on), its `capabilities` (below) and the `devices` it found, each with ggml's own backend name (`MTL`, `Vulkan`, `CPU`), description and memory |
| `engine/translate` (request) | Arto | `model`: the absolute path of a GGUF file Arto has downloaded and checked, left out when the engine needs none; `direction`: `"ja-en"` or `{"from": "auto" \| "en" \| "ja", "to": "en" \| "ja"}`, as `translation.direction` in `config.json`; `texts`. Answered with `texts`, one answer for each in the same order |
| `engine/chat` (request) | Arto | `model`, as above; `system` and `contextLength`, optional; `texts`. Answered with `texts`, one entry for each in the same order, through the model's own chat template: `{"text": …}`, or `{"error": {"code", "message"}}` when that text alone failed (ran out of tokens, `-32022`). The request as a whole fails only for what no text can answer: a missing model, a cancellation, the engine being replaced |
| `engine/progress` (notification) | engine | `model` and `loaded`, 0 to 1, while a model loads: at the start, every two percent, and at the end |
| `$/cancelRequest` (notification) | Arto | `{"id": …}`: give up on a request. LSP's own. The request is answered with error `-32800` |
| `exit` (notification) | Arto | The session is over; the engine exits. Closing its input means the same |

The engine reaches the network for nothing: a model is a path it is given.
It never writes a file.

#### Capabilities

| Field | What it says |
| --- | --- |
| `translate`, `chat` | Which requests the engine answers. Arto asks only for what is offered |
| `concurrency` | How many texts the engine works on at once. Arto gains nothing by keeping more than this in flight, and the text the reader is looking at would wait behind them. This engine says 16 |
| `progress` | Whether `engine/progress` is sent while a model loads |
| `modelFile` | `required`: every request names a model file, and one without is refused as invalid params. `optional`: a request may name one, and the engine has a model of its own otherwise. `unused`: the engine answers with a model of its own and ignores the field. This engine says `required` |

Arto calls `initialize` once right after installing an extension, to learn
what it offers, and again at the start of every session.

#### Devices

`"device": "auto"` loads the model on the first GPU and on the CPU when
there is none. When the GPU fails after that, the engine moves to the CPU
by itself: a model the driver cannot load, a context it cannot allocate, or
a request that fails while decoding is tried again on the CPU, and the
requests that were in flight are answered from there rather than failed.
The GPU is not tried again in that process; `backend` in the next
`initialize` of a new engine says what it chose.

That fallback was made to happen in the Linux machine, with lavapipe as
the GPU and a Vulkan layer that fails `vkAllocateMemory` on demand
(`scripts/vulkan-fault`): the weights refused, the context's compute buffer
refused, and an allocation refused during the first decode. The first two
ended with every text translated on the CPU; the third took the process
down, which is what the restart below is for. The record is
`bench/results/2026-12-30-linux-arm64-vm-vulkan-fault.txt`.

A driver can also take the whole process down (ggml aborts on a Vulkan
error it does not expect, and a device lost mid-decode is one). Arto then
sees the process gone, as it does for any crash, and starts the engine
again with `"device": "cpu"`: the model is loaded on the CPU and no GPU
code runs for the model. For that the engine hands llama.cpp an empty
device list, not merely zero offloaded layers: with the list unset,
llama.cpp still creates a backend for every GPU and gives it the batched
matrix products of a prompt, weights on the CPU or not. The fault layer
showed it: a `cpu` engine's context failed on the same Vulkan allocation
as the `auto` one's, and a fallback that had reached the CPU was still
taking 220 s for 20 texts on lavapipe, against 1.7 s once the list was
empty. The `devices` list in the answer still names the
GPU, since ggml enumerates devices on its own before the choice is read.

### Errors

| Code | Meaning | Arto's `builtin::Error` |
| --- | --- | --- |
| `-32020` | The model file cannot be read or loaded | `Runtime` (or `NotDownloaded`, if Arto handed over a path it had not checked) |
| `-32021` | No device can run the model: not even the CPU backend registered | `HostUnavailable` |
| `-32022` | The model produced no usable answer | `InvalidOutput` |
| `-32023` | Inference itself failed; the message says why | `Runtime` |
| `-32024` | This processor lacks instructions the CPU backend was compiled for; the message names them. Answered to `initialize`, before any backend code runs | `HostUnavailable` |
| `-32800` | The request was cancelled | none: the caller gave up already |
| the process is gone, or a request times out | | `HostUnavailable`, `Runtime("timed out")`, as today |

### Lifetime

Arto starts one engine for all its windows when a Built-in lens first asks,
and stops it with `exit` when it has had nothing to do for a while. The
engine releases a loaded model on its own after two minutes without a
request, as the built-in engine does, so an engine kept alive costs nothing
but its process.

## Linux and Windows

One executable per target, with ggml's Vulkan backend for the GPU and its CPU
backend as the fallback. Both were built and run in virtual machines (Debian
13 arm64 and Windows 11 arm64, four cores, no GPU); x86_64 was cross-built and
its links checked.

### The Vulkan loader is found at run time

ggml's Vulkan backend links the loader (`libvulkan.so.1`, `vulkan-1.dll`),
so a plain build does not start on a machine without one: Linux refuses the
executable, Windows shows a missing-DLL dialog before `main`. No patch to
ggml is needed to change that. The backend resolves every Vulkan call through
its own dispatcher (`VULKAN_HPP_DISPATCH_LOADER_DYNAMIC`) and calls the
loader directly for four symbols only: `vkGetInstanceProcAddr`,
`vkGetDeviceProcAddr`, `vkGetPhysicalDeviceFeatures2` and
`vkCmdCopyBuffer`. `src/vulkan.rs` defines those four in this crate and
forwards them to the loader opened with `dlopen` / `LoadLibrary` the first
time one is called. The linker takes our definitions, so the import of the
loader library disappears from the executable (`ldd` and
`dumpbin /dependents` list no Vulkan library). Without a loader the forwarded
`vkGetInstanceProcAddr` returns null, `ggml_vk_instance_init()` fails,
`ggml_backend_vk_reg()` registers nothing and the CPU backend is the only
device. With a loader and no usable device the same happens one step later.
With a loader and a device, Vulkan is used.

This is the cheapest way to carry: four `extern "system"` functions and
`libloading`, no fork of llama.cpp, nothing to rebase when `llama-cpp-2`
moves. The things that would break it are a new direct loader call in
ggml-vulkan (the link then fails loudly with an undefined symbol, which is
the right failure) or a Rust linker that stops preferring the crate's
definition over the import library (it has not; both platforms were
checked).

ggml leaves CPU-type Vulkan devices out unless `GGML_VK_VISIBLE_DEVICES` is
set, so lavapipe (Mesa's software Vulkan) is never picked by itself. The
measurement below says that default is right: lavapipe is slower than the
CPU backend and uses twice the memory.

### Building

Both targets build with the `vulkan` feature and the Vulkan SDK (for
`glslc`, the headers and the loader's import library: `llama-cpp-sys-2`
still puts `-lvulkan` / `vulkan-1.lib` on the link line, so the development
package has to be present at build time even though the finished executable
does not depend on the loader). What the builds needed
beyond `cargo build --release --features vulkan`, all of which `scripts/build.sh`
(Linux, macOS; `--target x86_64-unknown-linux-gnu` cross-builds from arm64
Linux) and `scripts\build.cmd` (Windows, arm64 or x64; `x64` on Windows on
ARM cross-builds) set up,
ending with the floor check described below:

| | Linux | Windows |
| --- | --- | --- |
| Compiler | gcc 14 | `clang-cl` (LLVM 23) with `CMAKE_GENERATOR=Ninja`. MSVC refuses `GGML_NATIVE=OFF` on ARM; on x86_64 it would do |
| C runtime | glibc, dynamic; the executable needs `GLIBC_` and `GLIBCXX_` versions listed below | static (`LLAMA_STATIC_CRT=1`, which with Ninja still needs a toolchain file setting `CMAKE_MSVC_RUNTIME_LIBRARY` to `MultiThreaded`, since the `cmake` crate only adds `/MT` for the Visual Studio generator) |
| Paths | | cargo's git checkout of llama.cpp exceeds 260 characters: `LongPathsEnabled`, `git config core.longpaths true`, and short `CARGO_HOME` / `CARGO_TARGET_DIR` |
| Cross to x86_64 | `crossbuild-essential-amd64` and a CMake toolchain file; `CMAKE_CROSSCOMPILING` turns every x86 SIMD option off, so the floor is set with `GGML_SSE42/AVX/AVX2/BMI2/FMA/F16C=ON` | `vcvarsarm64_amd64` and `clang-cl --target=x86_64-pc-windows-msvc` through a toolchain file that leaves `CMAKE_CROSSCOMPILING` FALSE: ggml then builds its shader generator with the same compiler, as an x64 program Windows on ARM runs under emulation. With it TRUE, ggml picks a host compiler itself, took the x64-targeting `cl.exe` first on PATH, and its nested configure failed. The same `GGML_*` floor, which clang-cl turns into `/arch:AVX2` |

### CPU floor

The CPU backend is compiled for one instruction set; there is no run-time
dispatch in a single executable (`GGML_CPU_ALL_VARIANTS` needs
`GGML_BACKEND_DL`, which means shared libraries beside the executable).
`llama-cpp-sys-2` sets `GGML_NATIVE=OFF` unless the Rust target is
`target-cpu=native`, so the builds never depend on the build machine. The
floor chosen:

- x86_64: x86-64-v3 (SSE4.2, AVX, AVX2, BMI2, FMA, F16C), the same set ggml
  picks for a non-native host build. Every x86 CPU since 2013 (Haswell,
  Excavator) has it; a machine without AVX2 is refused by `initialize`
  (below) instead of crashing, and the build scripts end by checking the
  compiler's actual flags against it rather than trusting defaults.
- arm64: `armv8.2-a+dotprod`. ggml's default, armv8-a with NEON, leaves out
  the dot-product instructions the Q4 kernels use, and it costs four times
  the speed: the experiment in the table below ran the same 20 texts in
  1.7 s instead of 6.7 s on four cores and in 5.6 s instead of 24.4 s on one,
  with identical translations. `+i8mm` adds nothing for Q4_0. Every Arm core
  since Cortex-A75 (2017), every Apple core and every Snapdragon has dotprod;
  what lacks it is the Cortex-A53/A55/A72 generation, up to the Raspberry
  Pi 4. The price is memory: the dot-product kernels repack the weights, and
  the peak went from 853 MB to 1.12 GB.

How the arm64 floor reaches the compiler: `GGML_CPU_ARM_ARCH`, which
clang-cl on Windows and the macOS build honour, and which `llama-cpp-sys-2`
on Linux pins to `armv8-a` after forwarding it (`build.rs`, the
`GGML_NATIVE` block). On Linux `scripts/build.sh` therefore also passes
`cmake/linux-arm64-floor.cmake` as `CMAKE_TOOLCHAIN_FILE`, which puts
`-march=armv8.2-a+dotprod` after `<FLAGS>` in `CMAKE_C_COMPILE_OBJECT` and
`CMAKE_CXX_COMPILE_OBJECT`; the last `-march` on a command line wins. That
is kept in this repository rather than in a fork of the sys crate, so that
there is nothing to rebase and the dependency stays the upstream one; the
toolchain file goes once upstream honours the variable on Linux (the change
is drafted, not filed). Because the flag then arrives from two places, each
build ends with `scripts/check-floor.sh` (`check-floor.ps1` on Windows),
which reads the command that compiled `ggml-cpu.c` from
`compile_commands.json` and compares its last `-march` (or its `-m…` /
`/arch:` set on x86_64) with the floor `--version` reports: a floor the
executable reports but the compiler never saw would refuse processors for
nothing, and one the compiler saw but the executable does not know would
crash them.

Ways to ship that floor, compared; none waits for upstream, and the last
row is what makes any of them safe:

| Way | What it takes | Verdict |
| --- | --- | --- |
| Run-time dispatch inside ggml (`GGML_CPU_ALL_VARIANTS`) | shared libraries beside the executable (`GGML_BACKEND_DL`); in a static build ggml's detection is compile-time (`ggml_cpu_has_dotprod` returns a constant, and the kernels are chosen by `#if`) | not for a single executable |
| Two engines in one file, the right one extracted and started | about twice the size, and a file written at run time | no |
| `GGML_CPU_ARM_ARCH` through the sys crate | the crate forwards every `GGML_*` variable to CMake, then on Linux arm64 pins `armv8-a` over it (`llama-cpp-sys-2/build.rs`, the `GGML_NATIVE` block); its Android branch already reads the variable, so the fix is those three lines, carried as a `[patch]` on a fork until upstream takes them. Windows (clang-cl) and macOS honour the variable today | not taken: a fork to keep rebased for three lines. The upstream change is drafted and waits for a decision to file it |
| A `-march` appended after ggml's | `CMAKE_C_COMPILE_OBJECT` / `CMAKE_CXX_COMPILE_OBJECT` in a toolchain file (`cmake/linux-arm64-floor.cmake`), or a compiler wrapper in `CC`/`CXX`; the last `-march` wins | taken, for Linux only, with the floor also in `GGML_CPU_ARM_ARCH` so that `--version` and the check below know it; `scripts/build.sh` holds both |
| Refuse a processor below the floor | `build.rs` reads the same `GGML_*` variables (`src/floor.rs`) and bakes the floor in; `initialize` answers `-32024` naming the missing features before any backend code runs (`src/cpu.rs`); `--version` prints the floor, and `scripts/check-floor.sh` compares it with the compiler's flags after each build | done; Arto shows the user the reason. There is no engine to fall back to: the WebAssembly one leaves Arto |

The refusal is checked on the Mac with a floor it lacks (`armv8.2-a+sve`):
`initialize` answered `-32024` in 6.5 ms, and the default build answers as
before. A processor without dotprod (`qemu-aarch64 -cpu cortex-a53`
running the Linux dotprod build) is refused the same way, naming `lse` and
`dotprod`, rather than killed by an illegal instruction. The check also covers what the base version
implies: `armv8.1-a` and later let the compiler emit LSE atomics anywhere in
the backend, so `lse` is required with them.

The engine runs as many threads as the cores it may use
(`available_parallelism`). Arto's in-process code fixed six, tuned for one
Mac; on the four-core machines here that oversubscription made ggml's
spinning workers stall each other and cost 14 times the speed (96 s against
6.7 s for the same 20 texts on Linux, 86 s for a single text on Windows).

### What was measured in the virtual machines

On 2026-12-30, in two vitro virtual machines on the same Apple M5 Max host:
Debian 13 arm64 (4 cores, 7 GB) and Windows 11 arm64 (4 cores, 8 GB), no
GPU in either. PLaMo 3 translate 0.8B Q4_0, the first 20 paragraphs of
`bench/lighthouse.md`, greedy sampling, sixteen requests in flight. The Mac
numbers quoted for comparison are the same 20 texts on Metal. Raw lines are
in `bench/results/2026-12-30-linux-arm64-vm.jsonl` and
`bench/results/2026-12-30-windows-arm64-vm.jsonl`; the one-command scripts'
own runs over the whole page are in the `*-measure.jsonl` files beside them
(the Mac's with Metal as well); the dotprod build's two runs are in
`2026-12-30-linux-arm64-vm-dotprod-measure.jsonl` and the x64 kit's emulated
run in `2026-12-30-windows-x64-emulated-measure.jsonl`, each with its first
run's translations in the `-translation.txt` beside it.

| Measure | Linux arm64 | Windows arm64 |
| --- | --- | --- |
| Executable, raw | 39,008,696 B (37.2 MiB); gzip 12.67 MB, zstd 6.70 MB, xz 5.46 MB | 48,106,496 B (45.9 MiB); gzip 15.53 MB |
| Dynamic dependencies | libstdc++, libgcc_s, libm, libc; needs `GLIBC_2.38` and `GLIBCXX_3.4.30` | kernel32, api-ms-win-core-synch-l1-2-0, ntdll, bcryptprimitives, advapi32; no vcruntime |
| Vulkan library among them | none | none |
| Start without a loader | `libvulkan1` removed: starts, `initialize` says `cpu`, 20 texts translated | `vulkan-1.dll` renamed away: starts, `cpu`, 20 texts in 10.3 s |
| Start with a loader and no device | ICD files moved away: `cpu` | the loader in System32 with no GPU: `cpu` |
| lavapipe (`GGML_VK_VISIBLE_DEVICES=0`) | `Vulkan0` = llvmpipe; 20 texts 92.3 s against 6.7 s on the CPU; peak 1.26 GB against 853 MB; translations 15 of 20 identical to the CPU's, 16 of 20 to Metal's, the rest word choice | not tried |
| 20 texts on the CPU, one thread a core (4), two runs | 6.74 s, 6.75 s; all in one request 6.83 s; first translation 2.2 s; cold start 0.64 s; peak 853 MB + client 13 MB | 8.22 s, 8.61 s; all in one 8.72 s; first 2.5 s; cold 2.9 s (Defender told to leave the engine alone) |
| The same pinned to one core | 24.5 s, 24.3 s; first 8.1 s | not measured |
| The same with the thread count fixed at six, as Arto's in-process code had it | 113 s, 96 s | 86 s for the first text alone; the second timed out at 120 s (Defender scanning as well) |
| wllama 4.0.0 with Arto's patch in WebKitGTK 2.54.5, one thread (no `SharedArrayBuffer` in that WebKit), two runs | 23.7 s, 23.8 s; first translation 0.93 s; model fetch 4.1 s + load 1.2 s | not run |
| Engine against wllama | 3.5 times faster on four threads; equal on one (24.4 s against 23.8 s) | |
| The CPU backend compiled for `armv8.2-a+dotprod` (experiment, CPU-only build) | 1.67 s, 1.71 s on four threads; 5.65 s, 5.62 s on one core; peak 1.12 GB; translations identical to the armv8-a build's. `+i8mm` on top changes nothing (1.72 s, 1.74 s; 5.9 s, 5.8 s) | not built |
| Translations against Metal, all in one request | 19 of 20 identical, one differs in word choice | 18 of 20; 19 of 20 against Linux |
| The whole page (301 texts) through `scripts/measure.sh` / `measure.ps1`, three runs | 106.0 s, 109.2 s, 113.1 s; all in one request 114.9 s; first translation 2.1–2.4 s; cold start 0.74 s; peak 860 MB; crash settled in 6.8 ms with 301 `Disconnected`; 150 cancelled, the kept 150 answered | 149.7 s, 153.3 s, 157.1 s; the one request of 301 texts hit bench's then 120 s default timeout (a limit, not a time; the scripts now allow 900 s); first 2.3–3.4 s; cold 1.19 s; peak not measured (bench reads it through `getrusage`, which Windows lacks); crash 0.7 ms, 301 `Disconnected`; 150 cancelled, 150 answered. Both machines drift about 3 % slower run after run |
| The whole page on the CPU backend compiled for `armv8.2-a+dotprod` by `scripts/build.sh`, three runs, three times | 75.2 s (the model's first read from disk since boot), 38.7 s, 38.9 s; again later, while the Windows machine ran its emulated measurement on the same host: 44.2 s, 39.5 s, 46.9 s; all in one request 39.5 s and 45.1 s; first translation 0.72–0.94 s; cold start 0.92–1.12 s; peak 1.18 GB; crash settled in 8.9 ms with 301 `Disconnected`; 150 cancelled, the kept 150 answered. Against the armv8-a build's 106–113 s, 2.8 times faster. A third time, in a fresh machine with the final executable and nothing else on the host: 23.1 s, 23.9 s, 24.2 s; all in one request 26.0 s; first translation 0.51–0.56 s; cold start 0.71 s; peak 1.18 GB; crash settled in 6.7 ms with 301 `Disconnected`; 150 cancelled, 150 answered (`2026-12-30-linux-arm64-vm-dotprod-final-measure.jsonl`). The gap between that and the earlier runs is wider than any run-to-run spread seen inside one machine and is not explained: it came with a different virtual machine and an idle host, so a four-core machine of this kind takes somewhere between 23 and 47 s for the page | not built: clang-cl with `GGML_CPU_ARM_ARCH=armv8.2-a+dotprod` through `scripts\build.cmd` is still to be run |
| The same page translated twice by the same build on the same machine | 263 of 301 paragraphs identical between the two dotprod runs, 262 against the one request; the rest differ in word choice (快晴 against 晴れた, 海図 against 港図). With sixteen requests in flight a text is decoded beside different neighbours each run, and the CPU backend's result depends on the batch. 264 of 301 identical to the Mac's Metal page. The third run: 258 of 301 identical to the earlier dotprod run, 262 to the Mac's, 262 to the emulated x64 run | the emulated x64 run below: 267 of 301 identical to the Mac's, 260 to the Linux dotprod run |
| A processor below the floor (`qemu-aarch64 -cpu cortex-a53` running the dotprod build) | `initialize` answers `-32024`, "this processor lacks lse, dotprod; the CPU backend was compiled for armv8.2-a+dotprod"; no illegal instruction | |
| The x86_64 executables, built by `scripts/build.sh --target x86_64-unknown-linux-gnu` and `scripts\build.cmd x64`, laid out as a kit (`bin/`, `bench/lighthouse.md`, `scripts/measure.*`, a README) | `--version` and `initialize` (backend `cpu`) answer under qemu-user, and the engine translated the first three paragraphs of the page there (`bench --limit 3`): 78.5 s for the three, 69 s to the first, 18 s cold start, every text in Japanese and identical to the arm64 build's; `scripts/check-smoke.sh` passed on that run (`2026-12-30-linux-x86_64-qemu-smoke.jsonl`) | `measure.ps1` ran to the end under x64 emulation on the arm64 machine: 500 s, 415 s, 518 s for the 301 texts, about 3.3 times the native arm64 build's; first 8.2–9.0 s; cold 11.8 s; crash 4.1 ms, 301 `Disconnected`; 150 cancelled, 150 answered; the one request of 301 texts hit the 120 s limit, which is what exposed it. Again with 900 s allowed and bench reporting failures: 423 s, 453 s, 641 s; the one request 614 s, no failure; crash 4.3 ms; 150 cancelled, 150 answered. Emulated times swing by half from run to run |
| Vulkan failing at each stage (`scripts/vulkan-fault/run.sh`, lavapipe as the GPU) | the weights refused: the CPU answered the 20 texts, 1.67 s, no failure; the compute buffer refused at context creation: the same, 1.61 s; an allocation refused during the first decode: the process died (ggml-vulkan does not catch that one) and bench saw the engine gone; `--device cpu` with every Vulkan allocation refused: 20 texts in 1.61 s and no allocation asked for | not tried |
| Crash mid-page | settled in 5.7 ms, 20 requests `Disconnected` | 3.2 ms, 20 `Disconnected` |
| Cancelling half a page | 10 cancelled, the kept 9 answered, a request after it answered | 10 cancelled, the kept 9 answered, a request after it answered (with the six-thread engine the kept ones had still been waiting at the 120 s timeout) |
| Client gone | the engine exits within 3 s of its stdin closing | |
| `engine/chat`, Qwen2.5-0.5B-Instruct Q4_K_M | the English question answered in 1.6 s; the Japanese one looped (「照明の改善、照明の改善、…」) until the token budget, error `-32022`. On Metal both answered in 1.3 s | not run |
| x86_64 cross-build | 40,242,024 B, ELF x86-64; needs libstdc++, libgcc_s, libm, libc (`GLIBC_2.38`), no Vulkan library; ggml-cpu compiled with `-march=x86-64 -msse4 -mavx -mavx2 -mbmi2 -mfma -mf16c`; `--version` and `initialize` (218 ms, backend `cpu`) answer under qemu-user | 49,788,416 B, machine x64, the same dependencies, ggml-cpu compiled with `/arch:AVX2`; `--version` answers under x64 emulation |

### What only a real machine can tell

- Vulkan on a GPU: speed against the CPU and against wllama's WebGPU path,
  correctness of the translations (the shaders ran only on lavapipe here),
  memory, and whether the installed driver's loader is found at
  `libvulkan.so.1` / `vulkan-1.dll`. `scripts/measure.sh` and
  `scripts/measure.ps1` run the whole set in one command and write a
  results directory to send back; both ran to the end here (the shell one
  on the Mac with Metal and in the Linux machine, the PowerShell one in the
  Windows machine, both without a GPU), so a run on a real GPU needs
  nothing but the two executables and the model.
- Thread count on hybrid CPUs (performance and efficiency cores, SMT):
  `available_parallelism` counts logical cores; llama.cpp's own tools use
  physical ones.
- How the x86_64 builds fare on an x86_64 processor: the Windows one
  translated the whole page under x64 emulation on the arm64 machine, the
  Linux one translated three paragraphs under qemu-user, and neither has
  met a real one. Both are laid out as one-command kits (the executables, bench, the
  document, the script, and a README naming the model's URL and SHA-256),
  kept outside the repository.

The chat failure on Linux is not a Linux bug but a property of greedy
decoding that the numeric difference between backends exposed: the same
model answered the same Japanese question on Metal and looped on the CPU.
Arto's in-process code samples the same way for chat as for translation
(`temperature: 0`, no repetition penalty), so the loop happens there under
the same conditions; the engine keeps that sampling so that the two stay
comparable, and the loop is recorded as an open issue rather than changed
here: a sampler of its own for chat (a repetition penalty, or temperature)
while translation stays greedy. What did change is the answer's shape:
`engine/chat` reports an error for each text, so the looping text comes
back as `{"error": {"code": -32022, …}}` and the others as `{"text": …}`;
a translation request still fails as a whole, since a page with a hole in
it is not a translation.

### For CI

`.github/workflows/ci.yml` does part of this. `check` runs `just ci` in
the Nix shell. `translate` builds on GitHub's x86_64 Linux, arm64 Linux and
x86_64 Windows runners with the build scripts (so the floor check runs),
refuses an executable with a Vulkan library (or `vcruntime`, `msvcp`) among
its dependencies, fetches the translation model, checks its SHA-256, and
translates the first paragraphs of `bench/lighthouse.md` over the protocol
with `bench --limit`; `scripts/check-smoke.sh` then wants every text
answered, on the CPU, in Japanese. That check passed on the Mac's CPU run
and on the x86_64 build's run under qemu-user, and failed as it should on
a Metal run and on a wrong count. Those runners are the only x86_64
processors the builds have met: nobody here has one, so the x86_64
executables had only run under emulation before. The workflow was written
without being run (it has not been pushed); the Windows job in particular
takes the Vulkan SDK from LunarG's installer and the compiler from the
runner's Visual Studio through `vswhere`, both untried.

Still to do:

- Windows arm64 (`windows-11-arm` runners) and macOS arm64 in the matrix;
  the former exercises `scripts\build.cmd` as it ran in the virtual
  machine, with clang-cl taking `GGML_CPU_ARM_ARCH`.
- Size under 64 MiB after each build.
- Start test on a runner without a loader (Linux without `libvulkan1`,
  Windows with `vulkan-1.dll` absent) and `initialize` answers `cpu`.
- A dotprod build under `qemu-aarch64 -cpu cortex-a53` must answer
  `initialize` with `-32024`, not die with an illegal instruction.
- glibc floor: the Linux executable needs the versions in the table above;
  building on the oldest supported distribution, or linking `libstdc++`
  statically (`-static-libstdc++ -static-libgcc`), keeps that from moving.
- `scripts/vulkan-fault/run.sh` on the Linux runners (lavapipe comes with
  `mesa-vulkan-drivers`), so that the fallback to the CPU stays exercised.
- Peak memory on Windows: bench reads it through `getrusage` and reports
  none there; a `GetProcessMemoryInfo` path is needed before a Windows GPU
  run can say what the Vulkan backend costs.

## Measuring

`bench` drives the engine the way Arto's page does: one text a request,
sixteen in flight. `--mode inproc` calls the same inference module in its
own process, which is what Arto's built-in engine does; `--mode engine`
starts the executable and speaks the protocol with it. `scripts/vulkan-fault`
holds a Vulkan layer and a runner that make the GPU path fail at the load,
at the context and at the first decode, and check that the CPU finishes
(see Devices above).

```sh
perl scripts/generate-document.pl 300 > bench/lighthouse.md
cargo build --release
target/release/bench --mode inproc --model <plamo.gguf> --doc bench/lighthouse.md --runs 3
target/release/bench --mode engine --model <plamo.gguf> --doc bench/lighthouse.md --runs 3
target/release/bench --mode crash  --model <plamo.gguf> --doc bench/lighthouse.md
target/release/bench --mode cancel --model <plamo.gguf> --doc bench/lighthouse.md
```

Every mode takes `--timeout <seconds>` for one request (120 by default),
`--device cpu` to initialize the engine on the CPU as Arto does after a
crash, and `--limit <n>` to use only the first texts of the document, which
is what a smoke test on a runner needs.

### What would change the decision

Written before the first measurement.

| Measure | Expected spread | What changes the decision |
| --- | --- | --- |
| Translations of the same texts, in process and over the protocol | none, with greedy sampling and the same batches | Any difference in the all-in-one run means the protocol changed the input; a difference in the page runs alone is batch composition and is accepted if the all-in-one run matches |
| A page of 300 short paragraphs, warm | about 5 % run to run | The engine more than 10 % slower than in process: the transport or the client's scheduling has to change (fewer, larger requests) |
| Time to the first translation | about 10 % | More than 200 ms slower: the page would visibly wait |
| Cold start: process start, `initialize`, model load, first translation | about 10 % | More than one second over the in-process load: the engine should be started ahead of the first lens, or kept alive longer |
| Peak resident memory | about 50 MB | The engine plus Arto's client more than 200 MB over the in-process peak: something is copied that should not be |
| Executable size, raw | fixed | Over 128 MiB cannot be an extension at all; over 64 MiB is worth trimming before release |
| A crash of the engine mid-page | | Any request still waiting after 10 s, or a client that never returns, is a design fault |
| Cancelling half a page | | The kept half must still be answered and a request after it answered |

Written before the Linux and Windows measurements, which run in virtual
machines (4 cores, no GPU, software Vulkan through lavapipe on Linux):

| Measure | Expected spread | What changes the decision |
| --- | --- | --- |
| Start without a Vulkan loader, with a loader and no device, and with lavapipe | | The process must start and `initialize` must answer in every case; a crash or a missing-library error before `main` means the loader shim does not work |
| Translations on lavapipe against the CPU and against Metal, the same 20 texts in one request | a few texts may differ by a token, since every backend sums floats in its own order | An empty, truncated or garbled answer, or more than a quarter of the texts differing, is a bug in the Vulkan path, not noise |
| lavapipe against the CPU, 20 texts | about 10 % | Faster than the CPU would be a surprise; ggml leaves CPU-type Vulkan devices out by default, and the measurement says whether that default is right |
| Engine on the CPU against wllama in WebKitGTK, the same texts, settings and thread count | about 10 % run to run in a virtual machine | The engine less than 1.5 times faster than wllama at the same thread count means the extension brings nothing to a machine without a usable GPU, and the CPU build is not worth shipping |
| Executable size on Linux and Windows, raw | fixed | As above: over 128 MiB cannot be an extension, over 64 MiB is worth trimming |
| A crash and a cancellation on Linux and Windows | | As above |

### What was measured

On 2026-12-30, on an Apple M5 Max with 128 GB, macOS 27.3.1, PLaMo 3
translate 0.8B Q4_0, `bench/lighthouse.md` (301 texts), greedy sampling.
Six processes of each mode, three pages each; in the second pass the modes
alternated with a minute's rest between processes, after the first pass had
drifted slower towards its end whichever mode was running.

| Measure | In process | Over the protocol |
| --- | --- | --- |
| Page of 301 texts, second pass, 9 runs | 3823–4335 ms, mean 3993 | 3839–4419 ms, mean 4064 (+1.8 %); within each pair of neighbouring processes +3.1 %, +2.6 %, −0.5 % |
| Page of 301 texts, first pass, 9 runs | 3818–3972 ms, mean 3881 | 3849–4417 ms, mean 4111; the last six runs drifted from 3876 to 4417 while in process had already finished |
| First translation of the page, 18 runs | 51.5–56.9 ms | 45.8–59.5 ms |
| Cold start to the first translation, 6 processes | 444–510 ms | 447–500 ms, of which process start and `initialize` 32–54 ms |
| Peak resident memory, 6 processes | 819–821 MB | engine 819–821 MB, client 8.7–9.9 MB |
| Translations | | identical in every all-in-one run (12 of 12); page runs identical in 35 of 36, the one difference an in-process run, one text (風見鶏 / 気象観測風見鶏) |
| Executable, macOS arm64 | | 11,217,936 bytes raw; gzip 3.47 MB, zstd 2.18 MB, xz 1.89 MB |
| Engine killed with 301 texts in flight | | all 301 failed as disconnected within 7 ms; a request after it failed at once |
| Half the page cancelled after the first answer | | the other 150 answered, in 2.0 s for the whole; a request after it answered |

None of the thresholds above was reached. Two things seen once, not
measured: the first start of a freshly built executable took 3.5 s in
`initialize`, which is the Metal shader library being compiled and cached by
the system (every later start took 32–54 ms); and the model's load sends
164 progress notifications, one for each tensor.

Measured outside the Bash sandbox of the agent that ran it: inside it,
Metal has no device.
