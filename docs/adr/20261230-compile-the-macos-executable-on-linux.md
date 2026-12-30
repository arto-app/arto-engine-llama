# Compile the macOS executable on Linux

Status: Accepted

## Context

Hosted macOS runners are scarce: jobs waiting for one are cancelled when none
comes free. A release without its macOS executable is of no use to most
readers of Arto.

## Decision

The macOS executable is compiled, linked and signed ad hoc on Linux, against
Apple's SDK.

## Alternatives considered

- Compile on a macOS runner. A release would wait for one, and a pull request
  could not afford to check the build.
- Leave macOS readers to build it themselves. Arto installs an executable, not
  a source tree.

## Consequences

- Every pull request builds the executable a release would ship.
- Nothing in the workflow can run it: whether it starts on a Mac, and runs a
  model with Metal, is tried by hand on the file a workflow made.
- Metal shaders cannot be compiled where it is built, so the Mac compiles them
  when the engine first starts.
- It carries no Developer ID and is not notarized.
