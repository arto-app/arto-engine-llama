# Run `nix develop` (or use direnv) first so every tool is on PATH.

set shell := ["bash", "-euo", "pipefail", "-c"]

# List the recipes.
default:
    @just --list

# Format every source.
fmt:
    cargo fmt --all
    nix fmt flake.nix

# Check formatting without changing files.
fmt-check:
    cargo fmt --all --check

# Lint with every warning as an error.
lint:
    cargo clippy --locked --workspace --all-targets -- -D warnings

# Run the tests that need neither a model nor a GPU.
test:
    cargo test --locked --workspace

# Stamp a copy of the manifests as a release does, to catch a lost placeholder.
stamp-check:
    tmp=$(mktemp -d) && cp Cargo.toml Cargo.lock "$tmp" && perl scripts/stamp-version.pl 0.0.0-ci "$tmp"

# Check the workflow files.
workflows:
    actionlint
    zizmor --offline --min-severity low .github

# Build the executable for a target and put it in dist/ under its asset name.
dist target suffix=(if target =~ "-windows-" { ".exe" } else { "" }) features=(if target =~ "-(linux|windows)-" { "--features vulkan" } else { "" }):
    cargo build --release --locked --target {{ target }} -p arto-engine-llama --bin arto-engine-llama {{ features }}
    mkdir -p dist
    cp target/{{ target }}/release/arto-engine-llama{{ suffix }} dist/arto-engine-llama-{{ target }}{{ suffix }}

# Write dist/arto-extension.json from the executables in dist/.
manifest version:
    cargo run --locked -p xtask -- manifest {{ version }} dist

# Everything CI runs, but for `workflows`, which it runs beside this.
ci: fmt-check lint test stamp-check
