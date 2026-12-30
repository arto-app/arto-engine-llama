# Fall back to the CPU when the GPU fails

Status: Accepted

## Context

A GPU that is found may still not run the model: the driver refuses it, the
memory does not suffice, or decoding fails halfway through a page. None of this
is known before it is tried, and the CPU can answer the same texts.

## Decision

When the GPU fails to load the model, to set up its context or to decode, the
engine loads the model on the CPU in the same process and answers there the
requests it was working on. That process does not try the GPU again.

A failure that takes the process down is Arto's to handle: it starts the engine
again and asks for the CPU. An engine asked for the CPU gives llama.cpp no GPU
at all.

## Alternatives considered

- Fail the requests and leave every retry to Arto. The reader would see errors,
  or wait for a new process, for something the engine can put right itself.
- Try the GPU again on the next request. A driver that failed once is likely to
  fail again, and each time costs a load.
- Keep the GPU visible and offload no layers. llama.cpp still hands it the
  prompt's matrix products, so a broken GPU goes on failing, and a slow one goes
  on being waited for.

## Consequences

- A GPU failure costs the reader time rather than the answer.
- The backend named when the session started may not be the one that answers
  later in it.
- A GPU that failed for a passing reason stays unused until a new process
  starts.
