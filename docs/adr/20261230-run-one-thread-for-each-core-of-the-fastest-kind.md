# Run one thread for each core of the fastest kind

Status: Accepted

## Context

The CPU backend ran one thread for each logical processor. ggml's workers
spin while they wait for each other, so a thread that another process pushed
off its core, or that sits on a slower core, holds every step. On a Mac with
eighteen cores and sixteen busy processes beside the engine, eight paragraphs
took two minutes with eighteen threads and half a second with six; idle, the
two differed by two times. Processors with cores of several kinds are common
on every system the engine ships for, and where there is no GPU the CPU is
the only path.

## Decision

The engine asks the operating system for the processor's physical cores and
how they rank, and runs one thread for each core of the fastest kind. When
the system does not describe its cores, it runs one thread for each logical
processor up to four, and one for every second processor above that. It never
runs more threads than the logical processors the process may use.

## Alternatives considered

- One thread for each logical processor, as before. Fastest on an idle
  machine; the collapse beside other work costs far more than that gains.
- One thread for each physical core of any kind. Slower cores still pace the
  fast ones at every step, which is why llama.cpp's own tools leave them out.
- A fixed number. It fits one machine: Arto's in-process code had six, and
  was fourteen times slower on a four-core machine.
- Leave the choice to llama.cpp. Its library takes the count from the caller;
  only its tools choose one.

## Consequences

- On an idle machine the CPU path is slower than it could be: by about two
  times on a Mac whose fastest kind is a third of its cores.
- Which cores are the fastest kind is the operating system's word, not a
  measurement. Where it describes the cores wrongly, or not at all, fewer
  threads run than could.
- On a processor of one kind with two threads per core, half the logical
  processors are left to the rest of the machine.
