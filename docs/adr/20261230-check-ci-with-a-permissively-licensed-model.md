# Check CI with a permissively licensed model

Status: Accepted

## Context

Whether a built executable can run a model is only known by running one, on the
processors the runners have. The engine's main use is translation with PLaMo,
whose community license restricts use beyond personal and academic purposes.

## Decision

CI runs a chat model under a permissive license, Qwen2.5-0.5B-Instruct
(Apache-2.0), and never fetches PLaMo.

## Alternatives considered

- Translate with PLaMo. Every contributor's pull request would have a
  workflow use it, under terms not written for that purpose.
- Run no model. A backend compiled wrongly would pass every other check and
  fail for the first reader.

## Consequences

- Loading, decoding and answering over the protocol are checked on every change.
- Translation is not: its prompt, its direction and its answers are checked by
  hand, with the measuring client.
