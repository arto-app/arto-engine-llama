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
    cargo clippy --locked --all-targets -- -D warnings

# Run the tests that need neither a model nor a GPU.
test:
    cargo test --locked

# Build the release executable.
build:
    cargo build --release --locked --bin arto-engine-llama

# Everything CI would run.
ci: fmt-check lint test
