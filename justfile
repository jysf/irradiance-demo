# irradiance-demo — command runner. Run `just` to list everything.

PORT := "8765"
SAMPLE := "../web/sample/nikon-d300s-cc0.dng"
# Reference SHA-256 of the sample's developed output (also in README.md).
SAMPLE_SHA := "72f319601d913714e32539146582e4869513375c43f3ba08f33fdbd52a97807e"
# Reference SHA-256 of the sample's monochrome DNG, Red mix (the mono page's download).
MONO_RED_SHA := "c5e1645f0cba06e3af6d64d0554ab0e00fda83d6326bbe565111c4a079d4eca9"

# Show all commands
default:
    @just --list

# Add the wasm32 target to rustup's stable toolchain and check for wasm-pack
install:
    rustup target add wasm32-unknown-unknown --toolchain stable
    @command -v wasm-pack >/dev/null || (echo "wasm-pack missing: cargo install wasm-pack" && exit 1)

# Serve web/ locally (rebuild the wasm first with `just build`)
dev:
    python3 -m http.server {{PORT}} --directory web

# Rebuild web/pkg (committed; CI does not build Rust, so commit the result)
build:
    ./build.sh

# Print the native SHA-256 of a developed DNG (defaults to the sample)
hash FILE=SAMPLE:
    cd demo-core && cargo run --release --bin hash -- {{FILE}}

# Also check the page's pixel-mapping and colour-matrix bookkeeping against the library
verify FILE=SAMPLE:
    cd demo-core && cargo run --release --bin hash -- --verify {{FILE}}

# Check the native hashes of the sample (developed output and the mono page's
# Red-mix DNG) against the references in README.md
test:
    #!/usr/bin/env bash
    set -euo pipefail
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    out=$(cd demo-core && cargo run --release --quiet --bin hash -- {{SAMPLE}} --mono-dng "$tmp")
    echo "$out"
    if ! printf '%s\n' "$out" | grep -q "{{SAMPLE_SHA}}"; then
        echo "✗ hash does not match the reference {{SAMPLE_SHA}}" >&2
        exit 1
    fi
    echo "✓ sample hash matches the reference"
    if ! printf '%s\n' "$out" | grep -E "^mono +Red " | grep -q "{{MONO_RED_SHA}}"; then
        echo "✗ monochrome DNG (Red) does not match the reference {{MONO_RED_SHA}}" >&2
        exit 1
    fi
    echo "✓ monochrome DNG hash matches the reference"

# Format check and clippy
lint:
    cd demo-core && cargo fmt --check
    cd demo-core && cargo clippy --release -- -D warnings

# Format in place
fmt:
    cd demo-core && cargo fmt

# Pre-push gate. Add `lint` here once `cargo fmt` and clippy pass on demo-core.
check: test
