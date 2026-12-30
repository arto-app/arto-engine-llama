# What a release holds

Arto installs the engine from the latest release of this repository that is not
a pre-release. That release holds the executable for each supported system,
uncompressed, and `arto-extension.json`, which names them.

| System | Executable |
| --- | --- |
| macOS on Apple silicon | `arto-engine-llama-aarch64-apple-darwin` |
| Linux on x86-64 | `arto-engine-llama-x86_64-unknown-linux-gnu` |
| Linux on arm64 | `arto-engine-llama-aarch64-unknown-linux-gnu` |
| Windows on x86-64 | `arto-engine-llama-x86_64-pc-windows-msvc.exe` |
| Windows on arm64 | `arto-engine-llama-aarch64-pc-windows-msvc.exe` |

Each executable is complete: the GPU backend, the CPU backend and the
third-party notices are inside it, and no other file is needed beside it. It
holds no model.

Arto starts the executable without arguments and speaks its
[engine protocol](https://github.com/arto-app/Arto/blob/main/docs/spec/engines.md)
over standard input and output.

## `arto-extension.json`

The format is
[Arto's](https://github.com/arto-app/Arto/blob/main/docs/spec/extensions.md).
This is what the engine writes in it:

```json
{
  "manifestVersion": 2,
  "kind": "engine",
  "id": "llama",
  "name": "llama.cpp engine",
  "version": "0.1.0",
  "description": "Runs the models of Arto's Built-in lenses with llama.cpp",
  "protocolVersion": 1,
  "executables": {
    "aarch64-apple-darwin": {
      "asset": "arto-engine-llama-aarch64-apple-darwin",
      "sha256": "<hex>"
    }
  }
}
```

- `kind` tells Arto that this is an engine rather than a driver. An Arto that
  knows only drivers refuses the manifest instead of taking it for one.
- `executables` has an entry for every system in the table above.
- `sha256` tells a damaged download from a whole one. It does not say who made
  the file: whoever can replace the executable can replace the manifest too.

The macOS executable is signed ad hoc, which Apple silicon requires to run it
at all. It is not notarized.
