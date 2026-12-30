# Build the Linux executables against the glibc Arto needs

Status: Accepted

## Context

A Linux executable runs only where glibc is at least as new as the symbols it
was linked with. Arto's own Linux build comes from Ubuntu 24.04 and needs glibc
2.39.

## Decision

The Linux executables are built on Ubuntu 24.04 and need glibc 2.39 at most, so
every system that runs Arto's build can run the engine.

## Alternatives considered

- Build on an older distribution. It would reach systems that cannot run Arto's
  build, at the price of an older compiler.
- Link statically against musl. Such an executable cannot load the system's
  Vulkan loader, and would never use a GPU.
- Build in the Nix development shell. Its glibc is newer than many readers'
  systems have.

## Consequences

- When Arto moves to a newer glibc, the engine may follow, and not before.
- A dependency or a runner image can raise what is needed without anyone
  noticing, so CI checks the highest version an executable asks for.
