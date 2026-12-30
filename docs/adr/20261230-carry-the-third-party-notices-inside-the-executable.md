# Carry the third-party notices inside the executable

Status: Accepted

## Context

The executable links llama.cpp, ggml and Rust crates, whose licenses ask that
their notices go with every copy. Arto installs the executable alone.

## Decision

The notices are folded into the executable, which prints them when asked.

## Alternatives considered

- Attach them to the release as a file. Arto does not fetch it, so the copy on
  a reader's machine would be without them.
- Keep them in the repository and link to it. A link is not the notice, and the
  repository moves on while the copy stays.

## Consequences

- Every copy carries the notices of what it was built from.
- The notices are part of the source, and a change of dependencies has to
  regenerate them.
