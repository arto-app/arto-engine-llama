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
| `initialize` (request) | Arto | `{"protocolVersion": 1}`. Answered with the engine's `name`, `version` and `backend` (`metal`, `vulkan`, `cpu`), its `capabilities` (below) and the `devices` it found, each with ggml's own backend name (`MTL`, `Vulkan`, `CPU`), description and memory |
| `engine/translate` (request) | Arto | `model`: the absolute path of a GGUF file Arto has downloaded and checked, left out when the engine needs none; `direction`: `"ja-en"` or `{"from": "auto" \| "en" \| "ja", "to": "en" \| "ja"}`, as `translation.direction` in `config.json`; `texts`. Answered with `texts`, one answer for each in the same order |
| `engine/chat` (request) | Arto | `model`, as above; `system` and `contextLength`, optional; `texts`. Answered the same way, through the model's own chat template |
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

### Errors

| Code | Meaning | Arto's `builtin::Error` |
| --- | --- | --- |
| `-32020` | The model file cannot be read or loaded | `Runtime` (or `NotDownloaded`, if Arto handed over a path it had not checked) |
| `-32021` | No device can run the model | `HostUnavailable` |
| `-32022` | The model produced no usable answer | `InvalidOutput` |
| `-32023` | Inference itself failed; the message says why | `Runtime` |
| `-32800` | The request was cancelled | none: the caller gave up already |
| the process is gone, or a request times out | | `HostUnavailable`, `Runtime("timed out")`, as today |

### Lifetime

Arto starts one engine for all its windows when a Built-in lens first asks,
and stops it with `exit` when it has had nothing to do for a while. The
engine releases a loaded model on its own after two minutes without a
request, as the built-in engine does, so an engine kept alive costs nothing
but its process.

## Linux and Windows

Not built here. What the sources say about a single executable that has to
start on a machine without a Vulkan loader:

- ggml's Vulkan backend links the loader (`Vulkan::Vulkan`, so
  `libvulkan.so.1` or `vulkan-1.dll`) and calls `vkGetInstanceProcAddr`
  directly to seed its dispatcher, at the revision Arto pins and at upstream
  `master` alike. A statically linked engine therefore needs the loader at
  process start: without it, Linux refuses to start the executable and
  Windows shows a missing-DLL dialog before `main`.
- Once the loader is present, a missing driver or GPU is handled:
  `ggml_backend_vk_reg()` catches the failure of `ggml_vk_instance_init()`
  and registers nothing, so the CPU backend is the only device and the
  engine falls back to it by itself.
- `dynamic-backends` (`GGML_BACKEND_DL`) builds each backend as a module
  beside the executable and loads whichever works. It requires a shared
  `ggml-base` as well, so it means several files beside the executable,
  which an extension cannot have. Embedding the modules in the executable
  and writing them to a cache directory at first start would work around
  that, at the cost of writing files the manifest does not name.
- The smaller change is in ggml itself: resolve `vkGetInstanceProcAddr`
  through `vk::detail::DynamicLoader`, which `dlopen`s the loader, and link
  against the Vulkan headers only. The dispatcher is already dynamic
  (`VULKAN_HPP_DISPATCH_LOADER_DYNAMIC` is set in `ggml-vulkan-types.h`),
  so the patch is the entry point and the handful of direct
  `vkGetInstanceProcAddr` calls. Until upstream takes such a change, it is
  a patch to carry over `llama-cpp-sys-2`'s vendored llama.cpp. On Windows
  alone, `/DELAYLOAD:vulkan-1.dll` with a `LoadLibrary` probe before
  `ggml_vk_instance_init()` would do the same without touching the Vulkan
  code.

## Measuring

`bench` drives the engine the way Arto's page does: one text a request,
sixteen in flight. `--mode inproc` calls the same inference module in its
own process, which is what Arto's built-in engine does; `--mode engine`
starts the executable and speaks the protocol with it.

```sh
perl scripts/generate-document.pl 300 > bench/lighthouse.md
cargo build --release
target/release/bench --mode inproc --model <plamo.gguf> --doc bench/lighthouse.md --runs 3
target/release/bench --mode engine --model <plamo.gguf> --doc bench/lighthouse.md --runs 3
target/release/bench --mode crash  --model <plamo.gguf> --doc bench/lighthouse.md
target/release/bench --mode cancel --model <plamo.gguf> --doc bench/lighthouse.md
```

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
