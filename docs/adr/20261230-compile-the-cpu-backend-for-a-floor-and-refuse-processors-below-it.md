# Compile the CPU backend for a floor and refuse processors below it

Status: Accepted

## Context

In a single executable, ggml's CPU backend is compiled for one instruction set.
The oldest arm64 set leaves out the dot-product instructions its kernels are
written for, which made translation about four times slower. Compiled for a
newer set, the backend dies with an illegal instruction on a processor that
lacks it.

## Decision

The CPU backend is compiled for a floor: `armv8.2-a+dotprod` on arm64
Linux and Windows, and x86-64-v3 (AVX2, BMI2, FMA, F16C) on x86_64. The engine
knows its floor, and on a processor below it refuses the session, naming what is
missing, before any of the backend runs.

## Alternatives considered

- Compile for the oldest processors. Every reader would wait for the few who
  have one.
- Let ggml choose its kernels at run time. It does so only with a library for
  each instruction set beside the executable, and an extension is one file.
- Fold two engines into one file and start the one that fits. It doubles the
  download and writes an executable to disk each time.
- Compile for the floor without the check. A processor below it would crash the
  engine, and the reader would not learn why.

## Consequences

- An arm64 processor of the Cortex-A72 generation, such as the Raspberry Pi 4's,
  and an x86_64 one without AVX2 cannot run the engine.
- The dot-product kernels hold the weights in another layout, which takes more
  memory.
- The floor the executable reports and the flags the compiler got can disagree,
  so every build has to compare them.
