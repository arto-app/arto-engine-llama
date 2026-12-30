# arto-engine-llama

An [Arto](https://github.com/arto-app/Arto) extension that runs GGUF models
with llama.cpp, for the Built-in lens destination.

## How it is built

- **Test first.** Red → green → refactor. Write the failing test before the
  code that makes it pass.
- **Each layer holds one thing.** Put a fact in the one layer that owns it,
  and nowhere else.

  | Layer | Holds |
  | --- | --- |
  | `docs/adr/` | one decision and why it was made |
  | `docs/spec/` | the behaviour users and other components can rely on |
  | Tests | the details that pin the behaviour down: rules, boundaries, tables |
  | Code | how it is done |
  | Commits | why a change was made |
  | Comments | why it is not done another way |

  Before writing, fixing or reviewing a record, read `docs/adr/README.md`;
  before writing, fixing or reviewing a spec, read `docs/spec/README.md`.
  Follow their writing order.
- **Dependencies are current.** Before adding or bumping one, look up its
  latest release in the registry. Do not copy a version from memory or from
  another repository. `arto-engine`, `arto-lsp` and `llama-cpp-2` are the
  exception: the first two are pinned to one revision of Arto, and the third
  to the revision Arto pins.

## Quality gate

Run `just ci` before reporting a change as done. CI runs the same recipe.

```sh
nix develop -c just ci
```

`just ci` needs neither a model nor a GPU. Running a model, with the measuring
client `bench` or on a GPU, needs a GGUF file: see `docs/measurements.md`. A
release build for Linux or Windows also needs the Vulkan SDK and the CPU floor
settings, which `scripts/build.sh` and `scripts\build.cmd` set up: see "Linux
and Windows" in `README.md`.

## What Arto relies on

Arto reads `arto-extension.json` and the names of the files beside it, starts
the executable, and speaks its engine protocol with it. The protocol is Arto's:
its [spec](https://github.com/arto-app/Arto/blob/main/docs/spec/engines.md)
and its `arto-engine` crate are the reference, and `docs/spec/engine.md` says
what this engine promises within it. A change to any of these needs the
matching change in [arto-app/Arto](https://github.com/arto-app/Arto).

The engine reaches the network for nothing: a model is a path it is given.

## Layout

| Path | What lives there |
| --- | --- |
| `src/protocol.rs` | what Arto and the engine say to each other |
| `src/server.rs`, `src/main.rs` | the engine's side of the session |
| `src/inference.rs` | the model, loaded once and answering several texts at a time |
| `src/vulkan.rs` | the Vulkan loader, found at run time |
| `src/floor.rs`, `src/cpu.rs` | the instruction set the CPU backend was compiled for, and whether this processor has it |
| `src/client.rs` | Arto's side, which the measuring client uses |
| `src/bin/bench.rs`, `bench/` | the measuring client, its document and results |
| `build.rs`, `cmake/` | the CPU floor and the toolchains |
| `xtask/` | writes `arto-extension.json` for a release |
| `scripts/` | what the builds, the workflows and `just ci` run |
| `docs/` | ADRs, specs |

## Language

- README, docs and commit messages: English
- Code comments, log and error messages: English

## Commits

Scoped Commits:

```
<scope>: <description>

<why this change is needed>
```

- The scope names where the change is, from the table below. Several scopes
  are joined with `, `; a change across the whole tree uses `treewide`.
- The description starts in lower case, has no trailing period, and stays
  within 72 characters.
- The body explains why. The code shows how; the tests show what.
- A release commit is `release: vX.Y.Z`.
- A breaking change says so in the body and carries a `BREAKING CHANGE:`
  trailer.

| Scope | Covers |
| --- | --- |
| `engine` | `src/server.rs`, `src/protocol.rs`, `src/main.rs`, `src/lib.rs` |
| `inference` | `src/inference.rs`, `src/vulkan.rs` |
| `cpu` | `src/cpu.rs`, `src/floor.rs`, `src/cores.rs`, `build.rs`, `cmake/` |
| `bench` | `src/bin/bench.rs`, `src/client.rs`, `bench/` |
| `xtask` | `xtask/` |
| `docs` | `README.md`, `docs/concept.md`, `docs/measurements.md` |
| `adr` | `docs/adr/` |
| `spec` | `docs/spec/` |
| `agents` | `AGENTS.md`, `.claude/` |
| `build` | `justfile`, `Cargo.toml`, `rust-toolchain.toml`, `.cargo/`, `scripts/` |
| `ci` | `.github/` |
| `nix` | `flake.nix`, `flake.lock` |
| `deps` | dependency updates |

Add a row when a new area appears.
