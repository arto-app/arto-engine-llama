# Find the Vulkan loader at run time

Status: Accepted

## Context

ggml's Vulkan backend links the Vulkan loader, a library a machine without a
GPU driver may not have. There, an executable that links it does not start at
all, although its CPU backend would have run the model.

## Decision

The executable does not link the Vulkan loader. It looks for one when it runs,
and works on the CPU when there is none.

## Alternatives considered

- Link the loader and require it. A machine without one shows a system error
  before the engine can say anything.
- Release one executable with Vulkan and one without. Arto installs one
  executable for each system and cannot tell which of the two a reader needs.
- Put the Vulkan backend in a library loaded when it is of use. An extension is
  a single file with nothing beside it.
- Patch ggml to load it. A fork of llama.cpp would have to follow every update.

## Consequences

- The same executable starts with and without a loader.
- The few loader functions ggml calls directly are defined in this repository.
  When ggml starts to call another, the link fails until it is added.
- Building still needs the Vulkan SDK.
