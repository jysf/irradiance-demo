# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

"Anatomy of a RAW": a static web page that runs the published `irradiance` crate (pure-Rust camera RAW library) as WebAssembly and shows each pipeline stage (sensor plane, filter mosaic, demosaic, colour transform, sRGB tone curve), a per-pixel trace, timings, and a corruption fuzzer. DNG input only. See README.md for the user-facing description.

## Commands

Commands are `just` recipes (`just` lists them):

```sh
just install   # add the wasm32 target to rustup's stable toolchain, check for wasm-pack
just build     # ./build.sh: rebuild web/pkg (wasm-pack, release, --target web)
just dev       # serve web/ at http://localhost:8765
just hash      # native SHA-256 of the sample's output (or `just hash path/to.dng`)
just verify    # same, plus --verify: checks the page's pixel-mapping/colour-matrix bookkeeping vs. the library
just test      # fails unless the sample's native hashes (developed output, tone-mapped output, Red-mix mono DNG) match the references
just check     # pre-push gate (currently just `test`)
```

There is no unit-test suite or JS build step; `just test` is the hash comparison. The page and the `hash` binary must agree on the reference hash. `just lint` (rustfmt + clippy) currently fails on pre-existing code, so it is not part of `check`.

## Architecture

- `demo-core/` is one Rust crate built as both `cdylib` and `rlib`. `src/lib.rs` holds all logic as plain Rust (runs on native and wasm32); `src/wasm.rs` is only the `wasm-bindgen` wrapper, compiled under `cfg(target_arch = "wasm32")`. Put logic in `lib.rs`, not `wasm.rs`, so the native `hash` binary can exercise it and keep the cross-platform hash check meaningful.
- Pipeline stages are indexed by the `STAGE_*` constants in `lib.rs` and the core keeps every intermediate buffer so the UI can show and trace them. Anything labelled as the library's value in the UI must come straight from an irradiance call; values the crate derives for display (normalised camera RGB, recovered colour matrix) are labelled "derived".
- The Tone curve step's comparison (`scene_region`, `tone_*` in `lib.rs`) runs `tone::tone_map_f32_into` on the unclamped sensor-geometry plane, developed in row bands on demand rather than stored. The clipped side is the same call with white point 1. `srgb` and its `sha256` stay the plain clipped output.
- `src/mono.rs` is the Monochrome DNG page's core (`MonoFile`: read, unpack, mix with `color::mono_mix_plane_into`, write with `dng::write::write_to_vec`), deliberately separate from `Developed` so it holds only two planes. `wasm.rs` exposes it as `MonoSession`.
- `web/` is the whole site, served as-is: `index.html`, `style.css`, `app.js` (UI, canvas rendering, trace), `corrupt-worker.js` (runs each damaged copy of the file in a separate worker so a panic/hang can't take the page down). `web/mono/` is the Monochrome DNG page (`index.html`, `mono.js`, `mono.css` on top of `../style.css`), sharing `web/pkg`.
- **`web/pkg/` (the compiled wasm + JS glue) is committed.** CI does not build Rust. After any change to `demo-core`, run `./build.sh` and commit the updated `web/pkg`, or the deployed site will not change.
- Deployment: every push to `main` publishes `web/` to GitHub Pages (`.github/workflows/pages.yml`, separate upload and deploy jobs on purpose).

## Gotchas

- `build.sh` explicitly puts rustup's stable toolchain first on `PATH`. A Homebrew `rustc` has no wasm32 std and fails with "can't find crate for `std`"; don't "simplify" that away.
- `irradiance` is pinned to the published crate (`0.3.2`, with the `write` feature for the monochrome DNG export) on purpose, to behave as an adopter would; don't switch to a path/git dependency.
- Output must be platform-independent (irradiance's tone curve is a LUT, not `powf`); avoid introducing float maths in `demo-core` that would make native and wasm hashes differ.
- The page rejects files over 100 megapixels before allocating, since irradiance never allocates on the caller's behalf.
