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

# Write THIRD-PARTY-LICENSES, which the executable carries, from the dependencies.
licenses:
    cargo about generate --locked --all-features -o THIRD-PARTY-LICENSES about.hbs

# Fail when THIRD-PARTY-LICENSES no longer matches the dependencies.
licenses-check:
    tmp=$(mktemp) && cargo about generate --locked --all-features -o "$tmp" about.hbs && diff -u THIRD-PARTY-LICENSES "$tmp"

# Check the workflow files.
workflows:
    actionlint
    zizmor --offline --min-severity low .github

# Build a target with scripts/build.sh and put it in dist/ under its asset name.
[unix]
dist target:
    sh scripts/build.sh --target {{ target }}
    mkdir -p dist
    cp target/{{ target }}/release/arto-engine-llama dist/arto-engine-llama-{{ target }}

# Write dist/arto-extension.json from the executables in dist/.
manifest version:
    cargo run --locked -p xtask -- manifest {{ version }} dist

# Everything CI runs, but for `licenses-check` and `workflows`, which it runs beside this.
ci: fmt-check lint test stamp-check
