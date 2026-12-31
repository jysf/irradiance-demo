//! The monochrome page: a colour (Bayer) DNG in, a monochrome DNG out.
//!
//! Lighter than [`crate::Developed`] on purpose. It reads the file and unpacks
//! the sensor plane once, then each mix is one `color::mono_mix_plane_into`
//! call into a second plane of the same size: about 4 bytes per photosite in
//! all, where the Anatomy page keeps every stage (about 20). That is what
//! lets the page take a 60 MP file in a browser tab.
//!
//! The written file is one linear 16-bit plane (`LinearRaw`, one sample)
//! from `dng::write::write_to_vec`, like a file from a monochrome camera.

use crate::{ascii_tag, check_size, err, info_from, json_str, Clock, Geometry, Info};
use irradiance::color::FilterPreset;
use irradiance::dng::write::{write_to_vec, Framing, WriteOptions};
use irradiance::ifd::{Container, Rational, Sensor};

/// The named mixes: index 0 is plain luminance, then irradiance's frozen
/// `FilterPreset`s in their published order.
pub fn preset_count() -> u32 {
    1 + FilterPreset::ALL.len() as u32
}

/// Display name of preset `i`, or `None` when out of range.
pub fn preset_name(i: u32) -> Option<&'static str> {
    if i == 0 {
        Some("Luminance")
    } else {
        FilterPreset::ALL.get(i as usize - 1).map(|p| p.name())
    }
}

/// Linear-sRGB weights of preset `i`. Luminance is the Rec. 709 / sRGB Y row,
/// exact rationals summing to one.
pub fn preset_weights(i: u32) -> Option<[Rational; 3]> {
    if i == 0 {
        Some([
            Rational { num: 2126, den: 10000 },
            Rational { num: 7152, den: 10000 },
            Rational { num: 722, den: 10000 },
        ])
    } else {
        FilterPreset::ALL.get(i as usize - 1).map(|p| p.weights())
    }
}

/// JSON list of the presets: `[{"name":..,"w":[r,g,b]},..]`, weights as
/// fractions for the page's sliders.
pub fn presets_json() -> String {
    let items: Vec<String> = (0..preset_count())
        .filter_map(|i| Some((preset_name(i)?, preset_weights(i)?)))
        .map(|(name, w)| {
            let f = |r: &Rational| f64::from(r.num) / f64::from(r.den);
            format!("{{\"name\":{},\"w\":[{:.6},{:.6},{:.6}]}}", json_str(name), f(&w[0]), f(&w[1]), f(&w[2]))
        })
        .collect();
    format!("[{}]", items.join(","))
}

/// A custom mix from three non-negative integer parts (the page's sliders),
/// normalised so the weights sum to exactly one, as the mixer requires.
pub fn custom_weights(r: u32, g: u32, b: u32) -> Result<[Rational; 3], String> {
    let sum = u64::from(r) + u64::from(g) + u64::from(b);
    if sum == 0 {
        return Err("a custom mix needs at least one channel above zero".into());
    }
    let den = i32::try_from(sum).map_err(|_| "custom mix parts are too large".to_string())?;
    // Each part is at most the sum, so it fits too.
    let part = |v: u32| Rational { num: v as i32, den };
    Ok([part(r), part(g), part(b)])
}

/// Printable ASCII only (what the DNG writer accepts), trimmed and capped at
/// 1024 bytes; `None` when nothing is left.
fn dng_ascii(s: &str) -> Option<String> {
    let clean: String = s.chars().filter(|c| (' '..='~').contains(c)).take(1024).collect();
    let clean = clean.trim().to_string();
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

/// DNG `WarpRectilinear` opcode ID (DNG 1.7.1, chapter 7).
const OPCODE_WARP_RECTILINEAR: u32 = 1;
/// DNG 1.3.0.0, the version that introduced `WarpRectilinear`.
const DNG_1_3: u32 = 0x0103_0000;

/// Flags of the first `WarpRectilinear` in an opcode list (big-endian, as DNG
/// stores every opcode list), or `None` when the list holds none or does not
/// parse.
fn first_warp_flags(list: &[u8]) -> Option<u32> {
    let be = |o: usize| list.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    let count = be(0)?;
    let mut at = 4usize;
    for _ in 0..count {
        let (id, flags, size) = (be(at)?, be(at + 8)?, be(at + 12)?);
        if id == OPCODE_WARP_RECTILINEAR {
            return Some(flags);
        }
        at = at.checked_add(16)?.checked_add(size as usize)?;
    }
    None
}

/// An OpcodeList3 holding one single-plane `WarpRectilinear` (N = 1): the warp
/// the consumer of a sensor-geometry plane still has to apply
/// (`opcode::sensor_geometry_warp(..).consumer()`, green's set after the
/// library resampled red and blue onto green). Big-endian throughout.
fn warp_opcode_list(w: &irradiance::opcode::WarpRect, flags: u32) -> Vec<u8> {
    let mut params = Vec::with_capacity(68);
    params.extend_from_slice(&1u32.to_be_bytes());
    for k in w.kr.iter().chain(w.kt.iter()).chain([w.cx, w.cy].iter()) {
        params.extend_from_slice(&k.to_be_bytes());
    }
    let mut list = Vec::with_capacity(20 + params.len());
    list.extend_from_slice(&1u32.to_be_bytes());
    list.extend_from_slice(&OPCODE_WARP_RECTILINEAR.to_be_bytes());
    list.extend_from_slice(&DNG_1_3.to_be_bytes());
    list.extend_from_slice(&flags.to_be_bytes());
    list.extend_from_slice(&(params.len() as u32).to_be_bytes());
    list.extend_from_slice(&params);
    list
}

/// TIFF `DateTime` form `YYYY:MM:DD HH:MM:SS`, checked for shape only.
fn tiff_date_time(s: &str) -> Option<&str> {
    let b = s.as_bytes();
    let shape_ok = b.len() == 19
        && b.iter().enumerate().all(|(i, &c)| match i {
            4 | 7 => c == b':',
            10 => c == b' ',
            13 | 16 => c == b':',
            _ => c.is_ascii_digit(),
        });
    shape_ok.then_some(s)
}

/// The largest baseline-JPEG preview the file embeds, as a byte range of the
/// input: the page shows it as the colour "before" view without developing
/// anything. `None` when the file has none.
fn largest_jpeg_preview(c: &Container, bytes: &[u8]) -> Option<(usize, usize, u32, u32)> {
    c.previews()
        .filter_map(Result::ok)
        .filter(|p| p.bytes.starts_with(&[0xFF, 0xD8]))
        .max_by_key(|p| u64::from(p.width) * u64::from(p.height))
        .and_then(|p| {
            let start = p.offset as usize;
            let end = start.checked_add(p.bytes.len())?;
            (end <= bytes.len()).then_some((start, end, p.width, p.height))
        })
}

/// One open file on the monochrome page.
pub struct MonoFile {
    pub info: Info,
    pub geo: Geometry,
    sensor: Sensor,
    raw: Vec<u16>,
    unique_camera_model: String,
    date_time: String,
    /// The colour JPEG preview's bytes, copied out of the file.
    jpeg: Option<(Vec<u8>, u32, u32)>,
    /// The current mix: its weights, a label for the DNG, and the plane.
    mix: Option<([Rational; 3], String, Vec<u16>)>,
    pub timings: Vec<(&'static str, f64)>,
}

impl MonoFile {
    /// Parse and unpack. Refuses a file that is already monochrome, and
    /// anything over [`crate::MAX_PIXELS`] before allocating.
    pub fn open(bytes: &[u8], now: Clock) -> Result<MonoFile, String> {
        let mut timings = Vec::new();
        let mut t = now();
        let c = Container::parse(bytes).map_err(err)?;
        let s = c.sensor().map_err(err)?;
        if s.color_filter.is_none() {
            return Err("This file is already monochrome (no colour filter array), so there is nothing to mix.".into());
        }
        check_size(s.width, s.height)?;
        let info = info_from(&c, bytes, &s);
        let unique_camera_model = ascii_tag(&c, bytes, 50708);
        let date_time = ascii_tag(&c, bytes, 306);
        let jpeg = largest_jpeg_preview(&c, bytes).map(|(a, b, w, h)| (bytes[a..b].to_vec(), w, h));
        let (ow, oh) = irradiance::develop::output_dimensions(&s).map_err(err)?;
        let geo = Geometry::new(&s, ow, oh);
        let n = now();
        timings.push(("parse", n - t));
        t = n;

        let mut raw = vec![0u16; (s.width as usize) * (s.height as usize)];
        irradiance::plane::unpack_into(&s, c.byte_order(), bytes, &mut raw).map_err(err)?;
        timings.push(("unpack", now() - t));
        Ok(MonoFile { info, geo, sensor: s, raw, unique_camera_model, date_time, jpeg, mix: None, timings })
    }

    /// Whether the file has a lens-distortion warp the DNG can carry.
    pub fn has_lens_warp(&self) -> bool {
        matches!(irradiance::opcode::sensor_geometry_warp(&self.sensor), Ok(Some(_)))
    }

    /// Mix with `weights` (`label` names it in the DNG's `Software`), unless
    /// the current plane already is that mix. Returns the mix's milliseconds,
    /// 0 when reused.
    pub fn set_mix(&mut self, weights: [Rational; 3], label: &str, now: Clock) -> Result<f64, String> {
        if let Some((w, l, _)) = &mut self.mix {
            if *w == weights {
                *l = label.to_string();
                return Ok(0.0);
            }
        }
        let t = now();
        let mut plane = match self.mix.take() {
            Some((_, _, buf)) => buf,
            None => vec![0u16; self.raw.len()],
        };
        let result = irradiance::color::mono_mix_plane_into(&self.sensor, &self.raw, &weights, &mut plane);
        // Keep the buffer for the next mix even on failure, but no stale mix.
        if let Err(e) = result {
            return Err(err(e));
        }
        self.mix = Some((weights, label.to_string(), plane));
        Ok(now() - t)
    }

    /// Preview size for a given maximum width (keeps aspect, never upscales).
    pub fn preview_dims(&self, max_w: u32) -> (u32, u32) {
        let (w, h) = (self.geo.out_w, self.geo.out_h);
        if w <= max_w {
            return (w, h);
        }
        (max_w, ((u64::from(h) * u64::from(max_w)) / u64::from(w)).max(1) as u32)
    }

    /// Box-downscaled RGBA8 preview of the current mix in the output frame
    /// (crop and orientation applied, lens warp not), sRGB-encoded with
    /// irradiance's tone curve.
    pub fn preview(&self, max_w: u32) -> Result<Vec<u8>, String> {
        let Some((_, _, plane)) = &self.mix else { return Err("no mix yet".into()) };
        let geo = self.geo;
        let (pw, ph) = self.preview_dims(max_w);
        let (ow, oh) = (geo.out_w, geo.out_h);
        let mut lin = vec![0u16; (pw as usize) * (ph as usize)];
        for py in 0..ph {
            let y0 = (u64::from(py) * u64::from(oh) / u64::from(ph)) as u32;
            let y1 = ((u64::from(py + 1) * u64::from(oh) / u64::from(ph)) as u32).max(y0 + 1).min(oh);
            for px in 0..pw {
                let x0 = (u64::from(px) * u64::from(ow) / u64::from(pw)) as u32;
                let x1 = ((u64::from(px + 1) * u64::from(ow) / u64::from(pw)) as u32).max(x0 + 1).min(ow);
                let (mut acc, mut n) = (0u64, 0u64);
                for y in y0..y1 {
                    for x in x0..x1 {
                        let (rx, ry) = geo.out_to_raw(x, y);
                        acc += u64::from(plane[(ry as usize) * (geo.raw_w as usize) + rx as usize]);
                        n += 1;
                    }
                }
                lin[(py as usize) * (pw as usize) + px as usize] = (acc / n.max(1)) as u16;
            }
        }
        let mut enc = vec![0u16; lin.len()];
        irradiance::tone::encode_srgb16_into(&lin, &mut enc).map_err(err)?;
        let mut out = vec![0u8; lin.len() * 4];
        for (k, &v) in enc.iter().enumerate() {
            let v8 = ((u32::from(v) * 255 + 32767) / 65535) as u8;
            out[k * 4..k * 4 + 4].copy_from_slice(&[v8, v8, v8, 255]);
        }
        Ok(out)
    }

    /// The embedded colour JPEG preview, if any.
    pub fn colour_jpeg(&self) -> Option<&[u8]> {
        self.jpeg.as_ref().map(|(b, _, _)| b.as_slice())
    }

    /// Write the current mix as a monochrome DNG: one linear 16-bit plane,
    /// already levelled (black 0, white 65535). The active area is stored,
    /// and the default crop and orientation carried over. Gain maps, the
    /// bad-pixel fix and any lateral chromatic aberration correction are in
    /// the samples; the lens-distortion warp that is left is written as
    /// OpcodeList3 (one single-plane `WarpRectilinear` with the source
    /// opcode's flags) when `lens_warp` is true.
    pub fn dng(&self, lens_warp: bool) -> Result<Vec<u8>, String> {
        let Some((_, label, plane)) = &self.mix else { return Err("no mix yet".into()) };
        let s = &self.sensor;
        let make = dng_ascii(&self.info.make);
        let model = dng_ascii(&self.info.model);
        let base_model = dng_ascii(&self.unique_camera_model)
            .or_else(|| dng_ascii(&format!("{} {}", self.info.make, self.info.model)))
            .unwrap_or_else(|| "Unknown camera".into());
        // A distinct UniqueCameraModel, so no reader applies the colour
        // camera's profile to a monochrome file.
        let unique = dng_ascii(&format!("{base_model} monochrome mix ({label})")).unwrap_or(base_model);
        let software = format!("irradiance mono demo, irradiance 0.3.2, mix {label}");
        let default_crop = match (s.default_crop_origin, s.default_crop_size) {
            (Some(o), Some(sz)) => Some((o, sz)),
            _ => None,
        };
        let warp = if lens_warp { irradiance::opcode::sensor_geometry_warp(s).map_err(err)? } else { None };
        let warp_list = warp.map(|g| {
            let flags = s.opcode_list_3.as_deref().and_then(first_warp_flags).unwrap_or(0);
            warp_opcode_list(g.consumer(), flags)
        });

        let mut o = WriteOptions::default();
        // StandardCrop stores the whole active area, like FullActiveArea, and is
        // the only framing that writes the caller's DefaultCrop.
        o.framing = Framing::StandardCrop;
        o.active_area = s.active_area;
        o.default_crop = default_crop;
        o.orientation = s.orientation.unwrap_or(1).clamp(1, 8) as u16;
        o.white_level = 65535;
        o.unique_camera_model = Some(&unique);
        o.make = make.as_deref();
        o.model = model.as_deref();
        o.software = Some(&software);
        o.date_time = tiff_date_time(&self.date_time);
        o.opcode_list_3 = warp_list.as_deref();
        write_to_vec(plane, s.width, s.height, &o, crate::MAX_PIXELS as usize).map_err(err)
    }

    /// What the page shows about the file, as JSON.
    pub fn info_json(&self) -> String {
        let i = &self.info;
        let g = &self.geo;
        let timings: Vec<String> = self.timings.iter().map(|(n, ms)| format!("[\"{n}\",{ms:.2}]")).collect();
        let jpeg = self.jpeg.as_ref().map(|(_, w, h)| format!("[{w},{h}]")).unwrap_or("null".into());
        format!(
            concat!(
                "{{\"make\":{},\"model\":{},\"raw_w\":{},\"raw_h\":{},\"out_w\":{},\"out_h\":{},",
                "\"orientation\":{},\"lens_warp\":{},\"jpeg\":{},\"timings\":[{}],\"plane_bytes\":{}}}"
            ),
            json_str(&i.make),
            json_str(&i.model),
            g.raw_w,
            g.raw_h,
            g.out_w,
            g.out_h,
            g.orientation,
            self.has_lens_warp(),
            jpeg,
            timings.join(","),
            self.raw.len() * 2
        )
    }
}
