# arto-engine-llama

An [Arto](https://github.com/arto-app/Arto) extension that runs GGUF models with
[llama.cpp](https://github.com/ggml-org/llama.cpp), for Arto's Built-in lenses.

A Built-in lens translates a page with PLaMo, or puts it through a chat model,
on the reader's own computer. Arto downloads the model and shows the answers;
this extension runs the model in between, on the GPU when there is one it can
use. It reaches the network for nothing.

## Install

> [!NOTE]
> This needs an Arto that supports engine extensions. Arto v0.51.0 runs the
> models itself and cannot use an engine.

In Arto's preferences, add the extension `arto-app/arto-engine-llama`. The
Built-in lenses then run their models through it; there is nothing else to set
up.

Arto fetches the executable for the reader's system from this repository's
latest release.

## Systems

| System | GPU | Processor | Also needed |
| --- | --- | --- | --- |
| macOS | Metal | Apple silicon | |
| Linux | Vulkan | x86-64 with AVX2, or arm64 with dot product | glibc 2.39 or newer |
| Windows | Vulkan | x86-64 with AVX2, or arm64 with dot product | |

Without a GPU the model runs on the processor, more slowly. On x86-64, Intel's
Haswell (2013) introduced what is needed; on arm64, a Raspberry Pi 4 is too old.
Arto says so when the processor is too old.

## How it behaves

- The GPU is tried first. When it fails, the engine loads the model on the CPU
  and answers there, so a page is finished rather than reported as an error.
- Vulkan is optional. A Linux or Windows machine without the Vulkan loader
  (`libvulkan.so.1`, `vulkan-1.dll`) starts the engine all the same, on the CPU.
- Each text of a page is answered on its own. One the model cannot answer
  leaves the others as they are.
- On the processor, the model computes with one thread for each core of the
  fastest kind the system reports, so other programs and slower cores do not
  hold it up. A processor with cores of several kinds was measured on a Mac
  only; on Linux and Windows the kinds are read from the system and have not
  been checked on such a machine.
- The model is released after two minutes without a request.

[docs/spec/engine.md](docs/spec/engine.md) describes all of this in full, with
the errors and what they mean.

## Development

Enter the development shell with `nix develop` (or copy `.envrc.sample` to
`.envrc` and `direnv allow`), then:

```sh
just fmt        # format every source
just ci         # format check, lint, tests; needs neither a model nor a GPU
just workflows  # check the workflow files
just licenses   # regenerate THIRD-PARTY-LICENSES after a change of dependencies
```

The design lives in [docs/concept.md](docs/concept.md), the decisions behind it
in [docs/adr/](docs/adr/), and the behaviour it promises in
[docs/spec/](docs/spec/).

### Building for release

```sh
just dist aarch64-apple-darwin  # build a target's executable into dist/
just manifest 0.1.0             # write dist/arto-extension.json for all of them
```

`just dist` runs `scripts/build.sh`, on macOS and Linux. On Windows,
`scripts\build.cmd` builds the executable.

### Linux and Windows

These builds need the Vulkan SDK, for `glslc`, the headers and the loader's
library. The finished executable does not depend on the loader.

```sh
sh scripts/build.sh                                    # this machine
sh scripts/build.sh --target x86_64-unknown-linux-gnu  # from arm64 Linux
```

```bat
scripts\build.cmd
scripts\build.cmd x64
```

The second line on Windows also cross-builds from Windows on ARM. Both scripts
set the instruction set the CPU backend is compiled for and end by comparing it
with the flags the compiler was given; a plain `cargo build` does neither.

- On Debian and Ubuntu, install `libvulkan-dev`, `glslc` and `spirv-headers`,
  and `crossbuild-essential-amd64` to cross-build.
- On Linux arm64, `llama-cpp-sys-2` pins the instruction set to `armv8-a`, so
  `cmake/linux-arm64-floor.cmake` appends another `-march` after it, and the
  last one wins. This spares a fork of the crate, and goes once upstream
  honours `GGML_CPU_ARM_ARCH` on Linux.
- On Windows, the compiler is `clang-cl` with Ninja, since ggml refuses MSVC on
  arm64. The C runtime is linked statically.
- On Windows, cargo's checkout of llama.cpp has paths longer than 260
  characters: set `LongPathsEnabled` in the registry and
  `git config --global core.longpaths true`, and keep `CARGO_HOME` and
  `CARGO_TARGET_DIR` short, such as `C:\c` and `C:\t`.

### Measuring

`bench` drives the engine the way Arto's page does and times it, given a GGUF
file:

```sh
cargo build --release
target/release/bench --mode engine --task translate \
  --model <plamo.gguf> --doc bench/lighthouse.md --runs 3
```

`scripts/measure.sh` and `scripts\measure.ps1` run the whole set on one machine.
[docs/measurements.md](docs/measurements.md) says how, which results would change
the design, and what has been measured so far.

### Releasing

Publish a GitHub Release for a new tag `vX.Y.Z` **as a pre-release**. The
release workflow builds the executable for every system, writes `arto-extension.json`,
attaches them all, and then makes the release the latest, which is when Arto
starts to offer it.

## License

MIT. See [LICENSE](LICENSE). The executable includes llama.cpp, ggml and Rust
crates under licenses of their own, which `arto-engine-llama --licenses` prints.
