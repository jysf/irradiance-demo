//! Native twin of the browser demo: develops a DNG with the same code and
//! prints the SHA-256 the web page shows, so the two can be compared.
//!
//!     cargo run --release --bin hash -- photo.dng [--verify]
//!
//! The `tonemap` line is the same hash for the output rolled off by the
//! library's tone map instead of clipped, at its default exposure and white
//! point; `--exposure E` and `--white-point W` set them, as the page's sliders
//! do.
//!
//! `--verify` also checks the page's output->raw mapping and recovered colour
//! matrix against the library's own output on random pixels, and the clipped
//! side of the tone comparison against the default output on every pixel.
//!
//! `--mono-dng DIR` writes the page's monochrome DNG for every mix into DIR
//! and prints each file's SHA-256 (Bayer files only). The lens warp, when the
//! file has one, is written as the page's default does; add `--no-lens-warp`
//! to leave it out.

use irradiance_demo_core::mono::{preset_count, preset_name, preset_weights, MonoFile};
use irradiance_demo_core::{hash_bytes, Developed};
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = || -> ! {
        eprintln!("usage: hash <file.dng> [--verify] [--exposure E] [--white-point W] [--mono-dng DIR [--no-lens-warp]]");
        std::process::exit(2);
    };
    const WITH_VALUE: [&str; 3] = ["--mono-dng", "--exposure", "--white-point"];
    let value = |name: &str| -> Option<String> {
        let at = args.iter().position(|a| a == name)?;
        Some(args.get(at + 1).cloned().unwrap_or_else(|| usage()))
    };
    let number = |name: &str| -> Option<f64> { value(name).map(|v| v.parse().unwrap_or_else(|_| usage())) };
    let mono_dir = value("--mono-dng");
    let exposure = number("--exposure").unwrap_or(1.0);
    let white_point = number("--white-point");
    let is_value = |i: usize| i > 0 && WITH_VALUE.contains(&args[i - 1].as_str());
    let Some(path) = args.iter().enumerate().find(|(i, a)| !a.starts_with("--") && !is_value(*i)).map(|(_, a)| a) else {
        usage()
    };
    let verify = args.iter().any(|a| a == "--verify");
    let lens_warp = !args.iter().any(|a| a == "--no-lens-warp");
    let bytes = std::fs::read(path).unwrap_or_else(|e| {
        eprintln!("cannot read {path}: {e}");
        std::process::exit(1);
    });
    let t0 = Instant::now();
    let clock = || t0.elapsed().as_secs_f64() * 1000.0;
    let d = match Developed::run(bytes, &clock) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{path}: {e}");
            std::process::exit(1);
        }
    };
    println!("sha256  {}", d.sha256);
    match d.tone_mapped_sha256(exposure, white_point) {
        Ok(sha) => {
            let white = white_point.map_or("default".into(), |w| w.to_string());
            println!("tonemap {sha}  exposure {exposure}, white point {white}, version {}", irradiance::tone::TONE_MAP_VERSION);
        }
        Err(e) => {
            eprintln!("{path}: tone map: {e}");
            std::process::exit(1);
        }
    }
    println!("output  {} x {} x {}", d.geo.out_w, d.geo.out_h, d.channels);
    for (name, ms) in &d.timings {
        println!("{name:<8}{ms:>9.1} ms");
    }
    if verify {
        let e = d.check_errors(5000);
        let pct = |q: f64| e[((e.len() as f64 - 1.0) * q) as usize];
        println!(
            "verify  {} px  |mapped - library| /65535: median {:.1}  p90 {:.1}  p99 {:.1}  max {:.1}",
            e.len(), pct(0.5), pct(0.9), pct(0.99), pct(1.0)
        );
        let (checked, bad) = d.check_ha(5000);
        if checked > 0 {
            println!("ha      {checked} photosites: Hamilton-Adams re-derivation vs library, {bad} mismatches");
            if bad > 0 {
                std::process::exit(1);
            }
        }
        match d.check_clip_path() {
            Ok((n, max)) => println!(
                "clip    {n} of {} samples of the comparison's clipped side differ from the default output, max {max} /65535",
                d.srgb.len()
            ),
            Err(e) => println!("clip    comparison unavailable: {e}"),
        }
        if let Some(m) = d.matrix {
            println!("matrix  {:?}", m);
        }
    }
    if let Some(dir) = mono_dir {
        // The monochrome page's own, lighter path: read, unpack, mix, write.
        let bytes = std::fs::read(path).unwrap_or_else(|e| {
            eprintln!("cannot read {path}: {e}");
            std::process::exit(1);
        });
        let mut m = MonoFile::open(&bytes, &clock).unwrap_or_else(|e| {
            eprintln!("{path}: monochrome: {e}");
            std::process::exit(1);
        });
        for i in 0..preset_count() {
            let (Some(name), Some(w)) = (preset_name(i), preset_weights(i)) else { continue };
            let ms = m.set_mix(w, name, &clock).unwrap_or_else(|e| {
                eprintln!("{path}: mix {name}: {e}");
                std::process::exit(1);
            });
            let dng = m.dng(lens_warp).unwrap_or_else(|e| {
                eprintln!("{path}: monochrome DNG ({name}): {e}");
                std::process::exit(1);
            });
            let out = std::path::Path::new(&dir).join(format!("mono-{}.dng", name.to_lowercase()));
            std::fs::write(&out, &dng).unwrap_or_else(|e| {
                eprintln!("cannot write {}: {e}", out.display());
                std::process::exit(1);
            });
            println!("mono    {name:<10} {}  {} bytes  mix {ms:.0} ms  {}", hash_bytes(&dng), dng.len(), out.display());
        }
    }
}
