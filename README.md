# Anatomy of a RAW

**Live demo: https://jysf.github.io/irradiance-demo/**

An interactive demo of [irradiance](https://crates.io/crates/irradiance), a
pure-Rust camera RAW library, compiled to WebAssembly. Open a DNG (or use the
bundled sample) and step through what happens to it:

1. **Sensor plane:** one number per photosite (`plane::unpack_into`)
2. **Filter mosaic:** the same numbers, painted by colour filter
3. **Demosaic:** two of every three colour values interpolated, by Hamilton-Adams
   directional interpolation (`demosaic::demosaic_into`)
4. **White balance + colour matrix**, crop and orientation (`color::develop_color_into`,
   or `develop::develop_into` for monochrome sensors)
5. **Tone curve:** sRGB encoding (`tone::encode_srgb16_into`), which clips at
   white, side by side with irradiance's highlight roll-off
   (`tone::tone_map_f32_into`, extended Reinhard), with exposure and white-point
   sliders

It also has:

- **One pixel, all the way through.** Hover anywhere to see that pixel's raw
  count, its filter colour, which way the demosaic's gradient classifier
  interpolated and from which neighbours, the white
  balance and colour matrix, the final sRGB value, and the same pixel through
  the tone map. Values labelled with a
  library call are exactly what irradiance produced.
- **What it cost.** Per-step timings, the buffers the page allocated, the
  network requests made while developing (zero), and a SHA-256 of the output.
- **Try to break it.** Damages the file 30 ways (truncation, bit flips,
  lying tag counts, offsets past the end, scrambled IFD entries) and runs
  every copy through the full pipeline in a separate worker. Each one either
  decodes or returns a typed error.

Nothing is uploaded: the file is read and developed inside the browser tab.

## Monochrome DNG (`/mono/`)

**https://jysf.github.io/irradiance-demo/mono/**

A second page, for black-and-white, infrared and astro photographers: open a
colour (Bayer) DNG, pick plain luminance, one of irradiance's five frozen
filter presets (Yellow, Green, Orange, Red, Ortho) or a custom R/G/B mix,
compare against the camera's embedded colour preview, and download a
**monochrome DNG**: one linear 16-bit plane (`LinearRaw`, one sample), like a
file from a monochrome camera, that raw editors open as a RAW.

- `color::mono_mix_plane_into` builds the plane at sensor geometry: levels,
  gain maps, the bad-pixel fix, lateral chromatic aberration correction,
  demosaic and the colour matrix are the library's. The `write` feature's
  `dng::write::write_to_vec` writes it (black 0, white 65535).
- Active area, default crop, orientation, make, model and date carry over;
  `UniqueCameraModel` gets a "monochrome mix" suffix so no reader applies the
  colour camera's profile.
- When the file has a lens-distortion warp (Leica Q2, Q3, SL3), an **Include
  lens correction** toggle (on by default) writes it as a single-plane
  `WarpRectilinear` in `OpcodeList3` for the raw editor to apply. The preview
  is uncorrected.
- It only reads, unpacks and mixes (`demo-core/src/mono.rs`): two 16-bit
  planes, about 4 bytes per photosite, so a 60 MP Leica Q3 opens in a few
  seconds in about 230 MB. The Anatomy page keeps every stage and needs
  several times that.

## Layout

```
demo-core/        Rust crate: the pipeline, previews, pixel trace (native + wasm32)
  src/lib.rs      everything the Anatomy page calls, as plain Rust
  src/mono.rs     the Monochrome DNG page: read, unpack, mix, write
  src/wasm.rs     wasm-bindgen wrapper (compiled only for wasm32)
  src/bin/hash.rs native twin: prints the same SHA-256 the page shows
web/              the static site
  index.html, style.css, app.js, corrupt-worker.js   Anatomy of a RAW
  mono/           the Monochrome DNG page (index.html, mono.js, mono.css)
  pkg/            built WebAssembly (committed, so the site is plain static files)
  sample/         the default DNG
build.sh          rebuilds web/pkg
```

## Build and run

Requires `rustup` with the `wasm32-unknown-unknown` target and `wasm-pack`.

```sh
./build.sh
python3 -m http.server 8765 --directory web
# open http://localhost:8765
```

`build.sh` calls rustup's stable toolchain explicitly. If a Homebrew `rustc`
comes first on `PATH`, a plain `cargo build --target wasm32-unknown-unknown`
fails with "can't find crate for `std`", because Homebrew's Rust ships no
wasm32 standard library.

## Same bytes, native and in the browser

```sh
cd demo-core
cargo run --release --bin hash -- ../web/sample/nikon-d300s-cc0.dng
# sha256  72f319601d913714e32539146582e4869513375c43f3ba08f33fdbd52a97807e
# tonemap 2f774ac0a3cf44f5e12542a0c43726328cd7a1a792aa8e1d6cb9525251aef8b9
```

The page shows the same hash for the same file. irradiance's tone curve is a
lookup table rather than `powf`, so the output does not depend on the
platform's maths library.

The `tonemap` line is the same image rolled off by the tone map at the
library's defaults (exposure 1, white point 4). `--exposure E` and
`--white-point W` change them, and the page can compute the hash for whatever
its sliders are set to.

Both sides of the page's comparison start from the library's unclamped plane
(`color::srgb_linear_plane_rows_f32_into`), because the default 16-bit linear
output has already lost everything above 1.0. The clipped side is the same tone
map with white point 1, which the library documents as a hard clip. `--verify`
compares it with the default output on every pixel: on the sample 0.02% of
samples differ, by at most 10 of 65535 encoded codes, from the plane's `f32`
rounding. That plane comes before any lens warp, so on files that carry one all
three views leave it out, and away from the centre the picture can sit more than
100 pixels from the final output (measured on a Leica Q3 file); the page and the
trace say so. The full-frame
view maps averaged pixels to keep the sliders quick; the loupe, trace and hash
use every pixel.

`--verify` also checks the page's own bookkeeping (mapping output pixels back
to photosites, and the colour matrix it recovers for the trace) against the
library's output on 5,000 random pixels. On files without opcode lists the
median difference is about 13/65535. Files with gain maps or lens corrections
(most phone DNGs, some Leicas) differ more, because those corrections happen
inside the develop step; the trace says so on those files.

`--verify` also re-derives the Hamilton-Adams demosaic (direction chosen and
resulting value, all three channels) on 5,000 random photosites and exits
non-zero if any differs from the library's output. That is what keeps the
trace's explanation of the demosaic honest.

On files whose `OpcodeList1` or `OpcodeList3` holds a required bad-pixel fix
or lens warp (Leica Q2, Q3, SL3), the stage-3 demosaic view and the trace's
recovered matrix come from irradiance's stage primitives, which apply gain
maps only, so the page runs those two on the sensor without those lists. The
developed stages and the monochrome mix use the full file.

`--mono-dng DIR` runs the Monochrome DNG page's path, writes the DNG for every
preset into `DIR` and prints each file's SHA-256, so the page's download can
be checked natively (for example with Adobe's `dng_validate`). It writes the
lens warp as the page's default does; add `--no-lens-warp` to leave it out.
`just test` also checks the sample's Red-mix DNG against a reference hash
(`69ce6116…`); the browser writes the same bytes.

## Limits

- DNG only. Vendor formats (NEF, CR2, ARW, RAF, ...) need converting first,
  keeping the mosaic (not "linear"):

  ```sh
  brew install dnglab      # or: cargo install dnglab
  dnglab convert photo.NEF photo.dng
  dnglab convert --embed-raw false photo.ARW photo.dng   # about half the size
  dnglab convert -r ~/raws ~/dngs                        # a folder (must exist)
  ```

  Adobe DNG Converter works too. Apple ProRAW is already demosaiced, so stages
  2 and 3 have nothing to show. The page repeats these commands at the bottom.
- The page refuses files over 100 megapixels before allocating anything:
  irradiance never allocates on the caller's behalf, so the caller sets the
  ceiling, and a browser tab has a few GB of WebAssembly memory at most.

## Deploying

Every push to `main` publishes `web/` to GitHub Pages
(`.github/workflows/pages.yml`). Run `./build.sh` and commit `web/pkg` after
changing `demo-core`.

## Licence

MIT OR Apache-2.0, like irradiance. The sample photo is CC0 (see
`web/sample/README.md`).
