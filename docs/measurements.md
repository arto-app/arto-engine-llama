# Measurements

How the engine is measured, which results would change the design, and what was
measured. The raw output is in `bench/results/`.

## Models

| Use | Model | SHA-256 |
| --- | --- | --- |
| Translation | [PLaMo 3 translate 0.8B Q4_0](https://huggingface.co/pfnet/plamo-3-translate-0.8b-GGUF/resolve/7de4409f84a9d70e3a5e87b81e84883d49f77b58/plamo-3-translate-0.8b-Q4_0.gguf) | `33deed2822f799de4d15bb03bea1ac40efa7d663d9239ee54cc7f65f5ab92917` |
| Chat | [Qwen2.5-0.5B-Instruct Q4_K_M](https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF/resolve/9217f5db79a29953eb74d5343926648285ec7e67/qwen2.5-0.5b-instruct-q4_k_m.gguf) | `74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db` |

PLaMo's community license restricts use beyond personal and academic purposes.
Qwen2.5-0.5B-Instruct is under Apache-2.0. CI runs only the chat model, so a
release's executables have never translated with PLaMo on the runners; the
translation results below come from the runs described here, by hand.

## How to measure

### With `bench`

`bench` drives the engine the way Arto's page does: one text a request, sixteen
in flight.

```sh
perl scripts/generate-document.pl 300 > bench/lighthouse.md
cargo build --release
target/release/bench --mode inproc --model <plamo.gguf> --doc bench/lighthouse.md --runs 3
target/release/bench --mode engine --model <plamo.gguf> --doc bench/lighthouse.md --runs 3
target/release/bench --mode crash  --model <plamo.gguf> --doc bench/lighthouse.md
target/release/bench --mode cancel --model <plamo.gguf> --doc bench/lighthouse.md
target/release/bench --mode engine --task chat --model <qwen.gguf> --doc bench/lighthouse.md --limit 3
```

| Mode | What it does |
| --- | --- |
| `inproc` | Calls the same inference module in its own process, as Arto did when it ran the models itself |
| `engine` | Starts the executable and speaks the protocol with it |
| `crash` | Kills the engine while a page is in flight |
| `cancel` | Gives up on half a page after its first answer |

Every mode takes:

- `--task translate|chat` for which request to send; `translate` unless set.
- `--timeout <seconds>` for one request; 120 unless set.
- `--device cpu` to initialize the engine on the CPU, as Arto does after a
  crash.
- `ARTO_ENGINE_THREADS=<n>` in the environment to fix the thread count the
  CPU backend runs, for comparing counts; without it the engine chooses as
  `docs/spec/engine.md` says.
- `--limit <n>` to use only the first texts of the document, which is what a
  smoke test on a runner needs.
- `--engine <executable>` and `--out <directory>` for the engine to start and
  where to put the answers.

`scripts/check-smoke.sh <directory> <texts> [translate|chat]` judges a run of
`bench` whose output was saved as `summary.jsonl` in its `--out` directory: every
text answered, on the CPU, and in Japanese when translated.

### On another machine

One command runs the start, the devices, the page three times, the same texts in
one request, a crash and a cancellation, and writes a results directory to send
back. It needs the two executables and the model.

```sh
sh scripts/measure.sh <arto-engine-llama> <bench> <plamo.gguf> [results-dir]
```

```bat
powershell -ExecutionPolicy Bypass -File scripts\measure.ps1 <arto-engine-llama.exe> <bench.exe> <plamo.gguf> [results-dir]
```

They allow 900 s for one request.

### With a failing GPU

`scripts/vulkan-fault` holds a Vulkan layer that fails `vkAllocateMemory` on
demand and a runner that makes the GPU path fail at the load, at the context and
at the first decode, and checks what the engine does. It needs Linux with
lavapipe (`mesa-vulkan-drivers`) and `libvulkan-dev`.

```sh
sh scripts/vulkan-fault/build.sh
sh scripts/vulkan-fault/run.sh <arto-engine-llama> <bench> <plamo.gguf> <results-dir>
```

## What would change the decision

Written before the first measurement:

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


Written before the thread-count runs on the Mac, after eight paragraphs had
once taken 16 s on its CPU:

| Measure | Expected spread | What changes the decision |
| --- | --- | --- |
| Eight paragraphs on the CPU of the Mac, with 18 threads (every core, the default), 12, 6 (the cores of the fastest kind), 4 and 2 | about 10 % run to run | A count more than 10 % ahead of 18 means the count must come from the cores, not the logical processors; every count within 10 % of the others means the slowness had another cause, such as the build's flags or other load |


## Results on macOS

On 2026-12-30, on an Apple M5 Max with 128 GB, macOS 27.3.1, PLaMo 3 translate
0.8B Q4_0, `bench/lighthouse.md` (301 texts), greedy sampling. Six processes of
each mode, three pages each; in the second pass the modes alternated with a
minute's rest between processes, after the first pass had drifted slower towards
its end whichever mode was running.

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


None of the thresholds above was reached. Two things seen once, not measured:
the first start of a freshly built executable took 3.5 s in `initialize`, which
is the Metal shader library being compiled and cached by the system (every later
start took 32–54 ms); and the model's load sends 164 progress notifications, one
for each tensor, which the engine has since thinned out to one every two percent.

A sandbox can hide the GPU: inside the one an agent's shell ran in, Metal had no
device. These were measured outside it.

Every Mac number here is from an executable whose Metal shaders are compiled
by the system at the first start, with no shader library built ahead of time:
the same condition as the released executable, which is compiled on Linux,
and as the Arto build that ships today. What was checked of the released
executable on this Mac is that it starts, answers `initialize`, translates on
Metal and carries a valid ad-hoc signature. Whether a shader library built
ahead of time, which only a Mac with Xcode can produce, would make it faster
was not measured; it is a candidate for a later improvement.

### Threads on the CPU

On 2026-12-30, on the same Mac, the first eight paragraphs of
`bench/lighthouse.md` with `--device cpu`, three pages of eight requests and
one request of all eight, with the thread count fixed through
`ARTO_ENGINE_THREADS`. The Mac reports two kinds of cores: six of the fastest
kind (`hw.perflevel0`, named Super) and twelve of the next (named
Performance); it names no efficiency cores.

With the machine idle (92–97 % idle before each run):

| Threads | Page of eight, 3 runs | All in one request | First answer |
| --- | --- | --- | --- |
| 18 (every core, the default until this change) | 226–335 ms | 313 ms | 179–285 ms |
| 12 | 256–278 ms | 287 ms | 207–221 ms |
| 6 (the cores of the fastest kind) | 455–479 ms | 492 ms | 371–392 ms |
| 4 | 547–593 ms | 637 ms | 454–490 ms |
| 2 | 982–1097 ms | 1839 ms | 823–851 ms |

With sixteen busy processes of another session beside the engine (8–10 %
idle), the same work:

| Threads | Page of eight | All in one request | First answer |
| --- | --- | --- | --- |
| 18 | 122 s (1 run) | 129 s | 64 s |
| 12 | 2.8 s (1 run) | 2.9 s | 2.5 s |
| 6 | 594–793 ms | 571 ms | 482–677 ms |
| 4 | 726–812 ms | 716 ms | 597–683 ms |
| 2 | 1265–1274 ms | 1262 ms | 1051–1062 ms |

Metal, for reference, answered the same eight in 93 ms beside the same
load. The build's flags were ruled out: the executable holds the dot-product
instructions (1116 `sdot`), BLAS is off and Accelerate on, as on Linux. The
request's shape was ruled out: the page and the single request agree in every
row but one.

So slower cores were not the cause: idle, 18 and 12 threads are the fastest,
and the threshold above was not reached by any smaller count. Other work on
the machine was: with every core given a spinning thread, the loss of a few
cores to other processes cost five hundred times, while six threads lost a
quarter. The engine now runs one thread for each core of the fastest kind,
six here, which costs two times on an idle Mac and holds under load. The 16 s
that prompted the runs was not recorded with the load of the time; that the
load caused it is an inference from these runs.

## Results on Linux and Windows

On 2026-12-30, in two vitro virtual machines on the same Apple M5 Max host:
Debian 13 arm64 (4 cores, 7 GB) and Windows 11 arm64 (4 cores, 8 GB), no GPU in
either. PLaMo 3 translate 0.8B Q4_0, greedy sampling, sixteen requests in flight.
Unless a row says otherwise, the CPU backend was compiled for `armv8-a` and the
texts are the first 20 paragraphs of `bench/lighthouse.md`. The Mac numbers
quoted for comparison are the same texts on Metal.

### The executable and how it starts

| Measure | Linux arm64 | Windows arm64 |
| --- | --- | --- |
| Executable, raw | 39,008,696 B (37.2 MiB); gzip 12.67 MB, zstd 6.70 MB, xz 5.46 MB | 48,106,496 B (45.9 MiB); gzip 15.53 MB |
| Dynamic dependencies | libstdc++, libgcc_s, libm, libc; needs `GLIBC_2.38` and `GLIBCXX_3.4.30` | kernel32, api-ms-win-core-synch-l1-2-0, ntdll, bcryptprimitives, advapi32; no vcruntime |
| Vulkan library among them | none | none |
| Start without a loader | `libvulkan1` removed: starts, `initialize` says `cpu`, 20 texts translated | `vulkan-1.dll` renamed away: starts, `cpu`, 20 texts in 10.3 s |
| Start with a loader and no device | ICD files moved away: `cpu` | the loader in System32 with no GPU: `cpu` |
| Client gone | the engine exits within 3 s of its stdin closing | |

### Translating the first paragraphs

| Measure | Linux arm64 | Windows arm64 |
| --- | --- | --- |
| 20 texts on the CPU, one thread a core (4), two runs | 6.74 s, 6.75 s; all in one request 6.83 s; first translation 2.2 s; cold start 0.64 s; peak 853 MB + client 13 MB | 8.22 s, 8.61 s; all in one 8.72 s; first 2.5 s; cold 2.9 s (Defender told to leave the engine alone) |
| The same pinned to one core | 24.5 s, 24.3 s; first 8.1 s | not measured |
| The same with the thread count fixed at six, as Arto's in-process code had it | 113 s, 96 s | 86 s for the first text alone; the second timed out at 120 s (Defender scanning as well) |
| Translations against Metal, all in one request | 19 of 20 identical, one differs in word choice | 18 of 20; 19 of 20 against Linux |
| Crash mid-page | settled in 5.7 ms, 20 requests `Disconnected` | 3.2 ms, 20 `Disconnected` |
| Cancelling half a page | 10 cancelled, the kept 9 answered, a request after it answered | 10 cancelled, the kept 9 answered, a request after it answered (with the six-thread engine the kept ones had still been waiting at the 120 s timeout) |

The engine then ran as many threads as the cores it may use; it now runs one
for each core of the fastest kind, which on these machines of one kind is the
same count (see "Threads on the CPU" above). Arto's in-process code fixed six,
tuned for one Mac; on these four-core machines that oversubscription made
ggml's spinning workers stall each other and cost 14 times the speed (96 s
against 6.7 s on Linux).

### Against wllama and lavapipe

On Linux arm64, the same 20 texts. On Windows neither was run.

| Measure | Result |
| --- | --- |
| wllama 4.0.0 with Arto's patch in WebKitGTK 2.54.5, one thread (no `SharedArrayBuffer` in that WebKit), two runs | 23.7 s, 23.8 s; first translation 0.93 s; model fetch 4.1 s + load 1.2 s |
| Engine against wllama | 3.5 times faster on four threads; equal on one (24.4 s against 23.8 s) |
| lavapipe (`GGML_VK_VISIBLE_DEVICES=0`, `Vulkan0` = llvmpipe) | 92.3 s against 6.7 s on the CPU; peak 1.26 GB against 853 MB; translations 15 of 20 identical to the CPU's, 16 of 20 to Metal's, the rest word choice |

ggml leaves CPU-type Vulkan devices out unless `GGML_VK_VISIBLE_DEVICES` is set,
so lavapipe is never picked by itself. That default is right: it is slower than
the CPU backend and uses more memory.

### The dot-product instructions

On Linux arm64, the same 20 texts, first as an experiment with a CPU-only build:

| CPU backend compiled for | Four threads | One core | Peak memory |
| --- | --- | --- | --- |
| `armv8-a` | 6.74 s, 6.75 s | 24.5 s, 24.3 s | 853 MB |
| `armv8.2-a+dotprod` | 1.67 s, 1.71 s | 5.65 s, 5.62 s | 1.12 GB |
| `armv8.2-a+dotprod+i8mm` | 1.72 s, 1.74 s | 5.9 s, 5.8 s | not recorded |

The translations are identical between the first two. The dot-product kernels
repack the weights, which is where the memory goes. `+i8mm` adds nothing for
Q4_0.

### The whole page

All 301 texts, through `scripts/measure.sh` and `scripts/measure.ps1`, three runs
each:

| Machine and build | Page | All in one request | First translation | Cold start | Peak | Crash |
| --- | --- | --- | --- | --- | --- | --- |
| Linux arm64, `armv8-a` | 106.0 s, 109.2 s, 113.1 s | 114.9 s | 2.1–2.4 s | 0.74 s | 860 MB | 6.8 ms |
| Linux arm64, `armv8.2-a+dotprod`, first | 75.2 s, 38.7 s, 38.9 s | 39.5 s | 0.72–0.85 s | 1.12 s | 1.18 GB | 8.9 ms |
| The same, later | 44.2 s, 39.5 s, 46.9 s | 45.1 s | 0.78–0.94 s | 0.92 s | 1.18 GB | 9.9 ms |
| The same, final executable in a fresh machine | 23.1 s, 23.9 s, 24.2 s | 26.0 s | 0.51–0.56 s | 0.71 s | 1.18 GB | 6.7 ms |
| Windows arm64, `armv8-a` | 149.7 s, 153.3 s, 157.1 s | over the 120 s allowed then | 2.3–3.4 s | 1.19 s | not measured | 0.7 ms |

- In every run the crash left 301 requests `Disconnected`, and of the page cut in
  half 150 were cancelled and the kept 150 answered.
- The `armv8-a` machines drift about 3 % slower run after run.
- The 75.2 s is the model's first read from disk since boot. The later run shared
  the host with the Windows machine's emulated measurement. The fresh machine had
  the host to itself.
- Against the `armv8-a` build's 106–113 s, the first dot-product runs are 2.8
  times faster. The gap between them and the final ones is wider than any
  run-to-run spread seen inside one machine and is not explained: it came with a
  different virtual machine and an idle host. A four-core machine of this kind
  takes somewhere between 23 and 47 s for the page.
- The one request on Windows hit `bench`'s default timeout, which is a limit and
  not a time; the scripts now allow 900 s.
- Peak memory is missing on Windows because `bench` reads it through `getrusage`,
  which Windows lacks. What the Vulkan backend costs there cannot be told until
  `bench` can read it another way.
- The Windows arm64 build for `armv8.2-a+dotprod`, with `clang-cl` through
  `scripts\build.cmd`, had not been run.

### The same page twice

With sixteen requests in flight a text is decoded beside different neighbours
each run, and the CPU backend's result depends on the batch. Of 301 paragraphs:

| Compared | Identical |
| --- | --- |
| The first two Linux dot-product runs with each other | 263 |
| The first of them with the one request | 262 |
| Linux dot-product with the Mac's Metal page | 264 |
| The final Linux run with the earlier dot-product run | 258 |
| The final Linux run with the Mac's | 262 |
| The final Linux run with the emulated x64 run | 262 |
| The emulated x64 run with the Mac's | 267 |
| The emulated x64 run with the first Linux dot-product run | 260 |

The rest differ in word choice (快晴 against 晴れた, 海図 against 港図).

### The x86_64 executables, under emulation

Cross-built by `scripts/build.sh --target x86_64-unknown-linux-gnu` and
`scripts\build.cmd x64`:

| Measure | Linux | Windows |
| --- | --- | --- |
| Executable | 40,242,024 B, ELF x86-64 | 49,788,416 B, machine x64 |
| Dynamic dependencies | libstdc++, libgcc_s, libm, libc (`GLIBC_2.38`); no Vulkan library | the same as the arm64 executable's |
| Flags of ggml-cpu | `-march=x86-64 -msse4 -mavx -mavx2 -mbmi2 -mfma -mf16c` | `/arch:AVX2` |
| Start | `--version` and `initialize` (218 ms, backend `cpu`) answer under qemu-user | `--version` answers under x64 emulation |
| Translating | The first three paragraphs (`bench --limit 3`) under qemu-user: 78.5 s, 69 s to the first, 18 s cold start; every text in Japanese and identical to the arm64 build's | The whole page through `measure.ps1` under x64 emulation: 500 s, 415 s, 518 s, about 3.3 times the native arm64 build's; first 8.2–9.0 s; cold 11.8 s |
| One request of 301 texts | | Hit the 120 s limit, which is what exposed it |
| Crash and cancellation | | 4.1 ms, 301 `Disconnected`; 150 cancelled, 150 answered |
| Again with 900 s allowed and `bench` reporting failures | | 423 s, 453 s, 641 s; the one request 614 s, no failure; crash 4.3 ms; 150 cancelled, 150 answered |

Emulated times swing by half from run to run. `scripts/check-smoke.sh` passed on
the run under qemu-user and on a run on the Mac's CPU, and failed as it should on
a Metal run and on a wrong count.

### A processor below the floor

- `qemu-aarch64 -cpu cortex-a53` running the Linux dot-product build:
  `initialize` answers `-32024`, "this processor lacks lse, dotprod; the CPU
  backend was compiled for armv8.2-a+dotprod". There is no illegal instruction.
- A build for the Mac with a floor it lacks (`armv8.2-a+sve`): `initialize`
  answered `-32024` in 6.5 ms, and the default build answers as before.

`lse` is asked for because `armv8.1-a` and later let the compiler emit those
atomics anywhere in the backend.

### Vulkan failing at each stage

On Linux, `scripts/vulkan-fault/run.sh` with lavapipe as the GPU. On Windows it
was not tried.

| What fails | What happened |
| --- | --- |
| The weights are refused | The CPU answered the 20 texts, 1.67 s, no failure |
| The compute buffer is refused at context creation | The same, 1.61 s |
| An allocation is refused during the first decode | The process died (ggml-vulkan does not catch that one) and `bench` saw the engine gone |
| Every allocation is refused, with `--device cpu` | 20 texts in 1.61 s, and no allocation asked for |

The last row holds because the engine gives llama.cpp an empty device list on the
CPU. With the list unset and zero layers offloaded, llama.cpp still created a
backend for every GPU and gave it the batched matrix products of a prompt: a
`cpu` engine's context failed on the same Vulkan allocation as the `auto` one's,
and a fallback that had reached the CPU was still taking 220 s for 20 texts on
lavapipe, against 1.7 s once the list was empty.

### Chat

| Machine | Qwen2.5-0.5B-Instruct Q4_K_M, an English and a Japanese question |
| --- | --- |
| Linux arm64, CPU | The English one answered in 1.6 s; the Japanese one looped (「照明の改善、照明の改善、…」) until the token budget, error `-32022` |
| macOS, Metal | Both answered in 1.3 s |
| Windows arm64 | Not run |

The loop is not a Linux bug but a property of greedy decoding that the numeric
difference between backends exposed. Arto's in-process code sampled the same way
for chat as for translation (`temperature: 0`, no repetition penalty), so the
loop happens there under the same conditions. The engine keeps that sampling so
that the two stay comparable. A sampler of its own for chat, with a repetition
penalty or a temperature, is the open question; translation stays greedy.

## What only a real machine can tell

- Vulkan on a GPU: speed against the CPU and against wllama's WebGPU path,
  correctness of the translations (the shaders ran only on lavapipe here),
  memory, and whether the installed driver's loader is found at
  `libvulkan.so.1` / `vulkan-1.dll`. `scripts/measure.sh` and
  `scripts/measure.ps1` both ran to the end here (the shell one on the Mac with
  Metal and in the Linux machine, the PowerShell one in the Windows machine, both
  without a GPU), so a run on a real GPU needs nothing but the two executables and
  the model.
- Thread count on hybrid CPUs under Linux and Windows: the engine takes the
  kinds of cores from the kernel's `cpu_capacity` rating or Intel's `cpu_core`
  device, and from Windows's efficiency classes, as the code reads them; no
  such machine ran it, and the virtual machines show one kind of core. The
  Mac's two kinds were measured (above).
- How the x86_64 builds fare on an x86_64 processor: the Windows one translated
  the whole page under x64 emulation, the Linux one three paragraphs under
  qemu-user, and in these measurements neither met a real one.

## Raw results

All in `bench/results/`. The translations beside a measurement are those of its
first run.

| Files | What they hold |
| --- | --- |
| [`2026-12-30-pass1.jsonl`](../bench/results/2026-12-30-pass1.jsonl) | macOS, the first pass of both modes |
| [`2026-12-30-pass2.jsonl`](../bench/results/2026-12-30-pass2.jsonl) | macOS, the second pass |
| [`2026-12-30-translation.txt`](../bench/results/2026-12-30-translation.txt) | macOS, the page translated |
| [`2026-12-30-macos-arm64-measure.jsonl`](../bench/results/2026-12-30-macos-arm64-measure.jsonl) | macOS with Metal, the whole page through `scripts/measure.sh` |
| [`2026-12-30-macos-threads.jsonl`](../bench/results/2026-12-30-macos-threads.jsonl) | macOS on the CPU, eight paragraphs at each thread count, idle and beside other load; each line carries its `threads` and `load` |
| [`2026-12-30-linux-arm64-vm.jsonl`](../bench/results/2026-12-30-linux-arm64-vm.jsonl) | Linux arm64, the first paragraphs: threads, instruction sets, lavapipe, wllama |
| [`2026-12-30-linux-arm64-vm-translation.txt`](../bench/results/2026-12-30-linux-arm64-vm-translation.txt) | Linux arm64, their translations on the CPU |
| [`2026-12-30-linux-arm64-vm-lavapipe-translation.txt`](../bench/results/2026-12-30-linux-arm64-vm-lavapipe-translation.txt) | Linux arm64, their translations on lavapipe |
| [`2026-12-30-linux-arm64-vm-wllama-translation.txt`](../bench/results/2026-12-30-linux-arm64-vm-wllama-translation.txt) | Linux arm64, their translations by wllama |
| [`2026-12-30-linux-arm64-vm-measure.jsonl`](../bench/results/2026-12-30-linux-arm64-vm-measure.jsonl) | Linux arm64, the whole page, `armv8-a` |
| [`2026-12-30-linux-arm64-vm-dotprod-measure.jsonl`](../bench/results/2026-12-30-linux-arm64-vm-dotprod-measure.jsonl) | Linux arm64, the whole page, `armv8.2-a+dotprod`, the first and the later run |
| [`2026-12-30-linux-arm64-vm-dotprod-translation.txt`](../bench/results/2026-12-30-linux-arm64-vm-dotprod-translation.txt) | Its translations |
| [`2026-12-30-linux-arm64-vm-dotprod-final-measure.jsonl`](../bench/results/2026-12-30-linux-arm64-vm-dotprod-final-measure.jsonl) | Linux arm64, the whole page, the final executable in a fresh machine |
| [`2026-12-30-linux-arm64-vm-dotprod-final-measure-translation.txt`](../bench/results/2026-12-30-linux-arm64-vm-dotprod-final-measure-translation.txt) | Its translations |
| [`2026-12-30-linux-arm64-vm-vulkan-fault.txt`](../bench/results/2026-12-30-linux-arm64-vm-vulkan-fault.txt) | Linux arm64, Vulkan failing at each stage |
| [`2026-12-30-linux-x86_64-qemu-smoke.jsonl`](../bench/results/2026-12-30-linux-x86_64-qemu-smoke.jsonl) | Linux x86_64 under qemu-user |
| [`2026-12-30-linux-x86_64-qemu-smoke-translation.txt`](../bench/results/2026-12-30-linux-x86_64-qemu-smoke-translation.txt) | Its translations |
| [`2026-12-30-windows-arm64-vm.jsonl`](../bench/results/2026-12-30-windows-arm64-vm.jsonl) | Windows arm64, the first paragraphs |
| [`2026-12-30-windows-arm64-vm-translation.txt`](../bench/results/2026-12-30-windows-arm64-vm-translation.txt) | Their translations |
| [`2026-12-30-windows-arm64-vm-measure.jsonl`](../bench/results/2026-12-30-windows-arm64-vm-measure.jsonl) | Windows arm64, the whole page |
| [`2026-12-30-windows-x64-emulated-measure.jsonl`](../bench/results/2026-12-30-windows-x64-emulated-measure.jsonl) | Windows x86_64 under emulation, the whole page, both runs |
| [`2026-12-30-windows-x64-emulated-translation.txt`](../bench/results/2026-12-30-windows-x64-emulated-translation.txt) | Its translations |
