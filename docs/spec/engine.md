# Running a model

What Arto, and anyone who starts the engine as Arto does, can rely on.

The protocol is Arto's: its
[specification](https://github.com/arto-app/Arto/blob/main/docs/spec/engines.md)
describes the connection, the messages and the error codes. This document says
what this engine does within it.

## What it offers

The engine says about itself, in its answer to `initialize`:

- It answers both translation and chat. Translation is for PLaMo's translation
  models; chat is for any model that carries a chat template.
- `concurrency` is 16. Several translations are generated at once and the others
  wait their turn. Chat answers are generated one at a time.
- It reports progress while a model loads.
- Every request has to name a model file. The engine has none of its own.
- `backend` is where the next model will be loaded: `metal` on macOS, `vulkan`
  on Linux and Windows, or `cpu`. `devices` lists what was found, including a
  GPU that is not going to be used.

Decoding is greedy: the likeliest token is always taken. A text may still come
out with a different word from one run to the next, since what is decoded beside
it affects the arithmetic, and so does the device.

A model stays loaded for two minutes after the last request and is then
released. The engine reaches the network for nothing and writes no file.

## Where the model runs

With `device` set to `auto`, or left out, the model is loaded on the first GPU,
and on the CPU when there is none. When the GPU fails, whether at loading the
model, at setting up its context or while decoding, the engine moves to the CPU
by itself and answers there the requests it was working on. It does not return
to the GPU in that process.

A GPU driver can also take the process down. The engine cannot recover from
that; Arto starts it again with `device` set to `cpu`.

With `cpu`, no model is given to a GPU, in whole or in part.

On the CPU, the model computes with one thread for each core of the fastest
kind the operating system reports, and never with more threads than the
processors the process may run on.

On Linux and Windows the engine starts without a Vulkan loader
(`libvulkan.so.1`, `vulkan-1.dll`) and uses the CPU. A Vulkan device that is
itself software running on the CPU is not used.

## When there is no answer

Each text is answered or refused on its own, in translation as in chat. The
request fails as a whole only for what none of its texts can escape.

| Code | When this engine answers with it |
| --- | --- |
| `-32020` | The model file is missing, or llama.cpp cannot load it |
| `-32021` | There is no device to run the model on, not even the CPU |
| `-32022` | A text got no usable answer: it does not fit the context, or the model answered nothing or did not finish within its room |
| `-32023` | Inference failed; the message says why. For a single text in chat: the model has no chat template |
| `-32024` | The processor is below the floor described below. Answered to `initialize` |
| `-32800` | The request was cancelled |

A small chat model can repeat itself until its room is used up, which ends in
`-32022`. The engine does not steer it away from that.

## The systems it runs on

| System | GPU | Processor | Also needed |
| --- | --- | --- | --- |
| macOS | Metal | Apple silicon | |
| Linux | Vulkan | x86-64 or arm64 | glibc 2.39 or newer |
| Windows | Vulkan | x86-64 or arm64 | |

The engine uses instructions that older processors lack, and needs them even
when a GPU runs the model:

- On x86-64: AVX2, BMI2, FMA and F16C (x86-64-v3).
- On arm64 under Linux and Windows: the dot-product instructions of Armv8.2
  (`armv8.2-a+dotprod`), which a Raspberry Pi 4 does not have.

Every Mac with Apple silicon is new enough.

A processor below this is refused at `initialize`, with a message naming what
it lacks. The engine never runs into an instruction the processor does not have.

## What it prints

Without an option the engine speaks the protocol. `--version` prints its version
and the floor it was compiled for:

```text
arto-engine-llama 0.1.0 (cpu floor armv8.2-a+dotprod)
```

`--licenses` prints the licenses of the software it includes, and `--help` the
options. Its log goes to standard error.
