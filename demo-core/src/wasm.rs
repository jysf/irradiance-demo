//! Browser bindings. Thin: every method forwards to `Developed`.

use crate::mono::{self, MonoFile};
use crate::{try_develop as try_develop_core, Developed};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    // `performance.now()` exists in both windows and workers.
    #[wasm_bindgen(js_namespace = performance)]
    fn now() -> f64;
}

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
}

#[wasm_bindgen]
pub struct Session {
    inner: Developed,
}

#[wasm_bindgen]
impl Session {
    /// Develop a whole DNG file. Throws the library's error message on failure.
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: Vec<u8>) -> Result<Session, JsError> {
        let clock = || now();
        Developed::run(bytes, &clock).map(|inner| Session { inner }).map_err(|e| JsError::new(&e))
    }

    pub fn info_json(&self) -> String {
        self.inner.info_json()
    }

    pub fn is_bayer(&self) -> bool {
        self.inner.is_bayer()
    }

    pub fn out_width(&self) -> u32 {
        self.inner.geo.out_w
    }

    pub fn out_height(&self) -> u32 {
        self.inner.geo.out_h
    }

    pub fn preview_width(&self, max_w: u32) -> u32 {
        self.inner.preview_dims(max_w).0
    }

    pub fn preview_height(&self, max_w: u32) -> u32 {
        self.inner.preview_dims(max_w).1
    }

    /// RGBA8, `preview_width x preview_height`.
    pub fn preview(&self, stage: u32, max_w: u32, brighten: bool) -> Vec<u8> {
        self.inner.preview(stage, max_w, brighten)
    }

    /// RGBA8, `w x h`, full resolution, output-frame coordinates.
    pub fn region(&self, stage: u32, x: u32, y: u32, w: u32, h: u32, brighten: bool) -> Vec<u8> {
        self.inner.region(stage, x, y, w, h, brighten)
    }

    pub fn trace_json(&self, x: u32, y: u32) -> String {
        self.inner.trace_json(x, y)
    }

    /// RGBA8 preview through the library's tone map (`white_point` 1 = hard clip).
    pub fn tone_preview(&mut self, max_w: u32, exposure: f64, white_point: f64) -> Result<Vec<u8>, JsError> {
        self.inner.tone_preview(max_w, exposure, Some(white_point)).map_err(|e| JsError::new(&e))
    }

    /// RGBA8, `w x h`, full resolution, through the library's tone map.
    pub fn tone_region(&self, x: u32, y: u32, w: u32, h: u32, exposure: f64, white_point: f64) -> Result<Vec<u8>, JsError> {
        self.inner.tone_region(x, y, w, h, exposure, Some(white_point)).map_err(|e| JsError::new(&e))
    }

    pub fn tone_trace_json(&self, x: u32, y: u32, exposure: f64, white_point: f64) -> Result<String, JsError> {
        self.inner.tone_trace_json(x, y, exposure, Some(white_point)).map_err(|e| JsError::new(&e))
    }

    /// SHA-256 of the full-resolution 16-bit tone-mapped output.
    pub fn tone_mapped_sha256(&self, exposure: f64, white_point: f64) -> Result<String, JsError> {
        self.inner.tone_mapped_sha256(exposure, Some(white_point)).map_err(|e| JsError::new(&e))
    }
}

/// Run the pipeline on (possibly corrupted) bytes; returns a JSON outcome.
#[wasm_bindgen]
pub fn try_develop(bytes: &[u8]) -> String {
    try_develop_core(bytes)
}

/// The monochrome page's file: read and unpacked once, mixed on demand.
#[wasm_bindgen]
pub struct MonoSession {
    inner: MonoFile,
}

#[wasm_bindgen]
impl MonoSession {
    /// Open a colour DNG. Throws on a monochrome file or the library's error.
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: &[u8]) -> Result<MonoSession, JsError> {
        let clock = || now();
        MonoFile::open(bytes, &clock).map(|inner| MonoSession { inner }).map_err(|e| JsError::new(&e))
    }

    pub fn info_json(&self) -> String {
        self.inner.info_json()
    }

    /// Mix with preset `i`; returns the milliseconds the mix took (0 if reused).
    pub fn mix_preset(&mut self, i: u32) -> Result<f64, JsError> {
        let w = mono::preset_weights(i).ok_or_else(|| JsError::new("no such preset"))?;
        let name = mono::preset_name(i).unwrap_or("preset");
        let clock = || now();
        self.inner.set_mix(w, name, &clock).map_err(|e| JsError::new(&e))
    }

    /// Mix with custom parts `r`, `g`, `b` (normalised to sum to one).
    pub fn mix_custom(&mut self, r: u32, g: u32, b: u32) -> Result<f64, JsError> {
        let w = mono::custom_weights(r, g, b).map_err(|e| JsError::new(&e))?;
        let label = format!("Custom R{r} G{g} B{b}");
        let clock = || now();
        self.inner.set_mix(w, &label, &clock).map_err(|e| JsError::new(&e))
    }

    pub fn preview_width(&self, max_w: u32) -> u32 {
        self.inner.preview_dims(max_w).0
    }

    pub fn preview_height(&self, max_w: u32) -> u32 {
        self.inner.preview_dims(max_w).1
    }

    /// RGBA8, `preview_width x preview_height`, of the current mix.
    pub fn preview(&self, max_w: u32) -> Result<Vec<u8>, JsError> {
        self.inner.preview(max_w).map_err(|e| JsError::new(&e))
    }

    /// The embedded colour JPEG preview, or an empty array when there is none.
    pub fn colour_jpeg(&self) -> Vec<u8> {
        self.inner.colour_jpeg().map(<[u8]>::to_vec).unwrap_or_default()
    }

    /// The bytes of a monochrome DNG of the current mix.
    pub fn dng(&self, lens_warp: bool) -> Result<Vec<u8>, JsError> {
        self.inner.dng(lens_warp).map_err(|e| JsError::new(&e))
    }
}

/// JSON list of the presets with their weights.
#[wasm_bindgen]
pub fn mono_presets_json() -> String {
    mono::presets_json()
}
