//! Explains irradiance 0.2.6's Hamilton-Adams demosaic for ONE photosite.
//!
//! The library does not expose its intermediate decisions, so this module
//! re-derives them from the documented kernel (`irradiance::demosaic`, pass 1
//! green, pass 2 red/blue) so the trace can say which direction the gradient
//! classifier picked and from which samples. Every result carries `calc`, the
//! value this re-derivation produces, and the page shows the library's own
//! output next to it; `Developed::check_ha` asserts the two agree, so the
//! explanation cannot drift from the library without `--verify` failing.
//!
//! Only interior photosites (2 px from every edge) are explained. Near the
//! edge the library reflects the border, which is not worth re-deriving here.

use crate::Developed;

/// How one colour channel of one pixel was obtained.
pub struct HaChannel {
    /// "own" (measured), "green" (pass 1), "diag" (pass 2, red/blue site),
    /// "diff" (pass 2, green site).
    pub how: &'static str,
    /// Axis the classifier chose: "h", "v", "nwse", "nesw", or "tie".
    /// Empty for "own" and "diff".
    pub axis: &'static str,
    /// The two classifier values compared (lower wins). Zero for "own"/"diff".
    pub cl: [i32; 2],
    /// Same-colour samples on the chosen axis (all four on a tie).
    pub pts: Vec<i32>,
    /// Second-difference correction on the chosen axis (sum of both on a tie is
    /// not meaningful, so a tie reports the horizontal / first one).
    pub lap: i32,
    /// This module's value for the channel.
    pub calc: i32,
}

fn rnd4(n: i32) -> i32 {
    (n + 2).div_euclid(4)
}
fn rnd8(n: i32) -> i32 {
    (n + 4).div_euclid(8)
}
fn clamp(n: i32) -> i32 {
    n.clamp(0, 65535)
}

/// Lower classifier wins; tie averages both predictors.
/// Returns (axis index 0|1|2 for first|second|tie, rounded value).
fn pick(cl_a: i32, cl_b: i32, pred_a: i32, pred_b: i32) -> (usize, i32) {
    if cl_a < cl_b {
        (0, rnd4(pred_a))
    } else if cl_b < cl_a {
        (1, rnd4(pred_b))
    } else {
        (2, rnd8(pred_a + pred_b))
    }
}

impl Developed {
    /// The Hamilton-Adams explanation for the photosite at (rx, ry), one entry
    /// per channel (R, G, B). `None` for non-Bayer data or near the edge.
    pub fn ha_explain(&self, rx: u32, ry: u32) -> Option<[HaChannel; 3]> {
        let cam = self.cam.as_ref()?;
        let (w, h) = (self.geo.raw_w, self.geo.raw_h);
        if rx < 2 || ry < 2 || rx + 2 >= w || ry + 2 >= h {
            return None;
        }
        let here = usize::from(self.cfa_at(rx, ry)?);
        let raw = |dx: i32, dy: i32| -> i32 {
            let x = (rx as i32 + dx) as usize;
            let y = (ry as i32 + dy) as usize;
            i32::from(self.raw[y * w as usize + x])
        };
        // The library's finalised green plane (pass 1 never changes it again).
        let green = |dx: i32, dy: i32| -> i32 {
            let x = (rx as i32 + dx) as usize;
            let y = (ry as i32 + dy) as usize;
            i32::from(cam[(y * w as usize + x) * 3 + 1])
        };
        let own = |v: i32| HaChannel { how: "own", axis: "", cl: [0, 0], pts: vec![], lap: 0, calc: v };
        let mut out = [own(0), own(0), own(0)];

        if here == 1 {
            // Green site: green is measured; each primary comes from its two
            // same-colour neighbours by a colour-difference interpolation.
            out[1] = own(raw(0, 0));
            let gc = green(0, 0);
            for (dx, dy) in [(1, 0), (0, 1)] {
                let ch = usize::from(self.cfa_at((rx as i32 + dx) as u32, (ry as i32 + dy) as u32)?);
                let (p1, p2) = (raw(-dx, -dy), raw(dx, dy));
                let lap = green(-dx, -dy) - 2 * gc + green(dx, dy);
                out[ch] = HaChannel {
                    how: "diff",
                    axis: "",
                    cl: [0, 0],
                    pts: vec![p1, p2],
                    lap,
                    calc: clamp(rnd4(2 * (p1 + p2) - lap)),
                };
            }
        } else {
            // Red/blue site. Pass 1: green along the lower-gradient axis.
            let c = raw(0, 0);
            let lap_h = raw(-2, 0) - 2 * c + raw(2, 0);
            let lap_v = raw(0, -2) - 2 * c + raw(0, 2);
            let cl_h = (raw(-1, 0) - raw(1, 0)).abs() + lap_h.abs();
            let cl_v = (raw(0, -1) - raw(0, 1)).abs() + lap_v.abs();
            let gh = 2 * (raw(-1, 0) + raw(1, 0)) - lap_h;
            let gv = 2 * (raw(0, -1) + raw(0, 1)) - lap_v;
            let (which, v) = pick(cl_h, cl_v, gh, gv);
            let (axis, pts, lap) = match which {
                0 => ("h", vec![raw(-1, 0), raw(1, 0)], lap_h),
                1 => ("v", vec![raw(0, -1), raw(0, 1)], lap_v),
                _ => ("tie", vec![raw(-1, 0), raw(1, 0), raw(0, -1), raw(0, 1)], lap_h),
            };
            out[1] = HaChannel { how: "green", axis, cl: [cl_h, cl_v], pts, lap, calc: clamp(v) };
            out[here] = own(c);

            // Pass 2: the opposite primary from the four diagonals, directed to
            // the lower-gradient diagonal, corrected by the finalised green.
            let gc = green(0, 0);
            let lap_p = green(-1, -1) - 2 * gc + green(1, 1);
            let lap_n = green(1, -1) - 2 * gc + green(-1, 1);
            let (nw, ne, sw, se) = (raw(-1, -1), raw(1, -1), raw(-1, 1), raw(1, 1));
            let cl_p = (se - nw).abs() + lap_p.abs();
            let cl_n = (sw - ne).abs() + lap_n.abs();
            let dp = 2 * (nw + se) - lap_p;
            let dn = 2 * (ne + sw) - lap_n;
            let (which, v) = pick(cl_p, cl_n, dp, dn);
            let (axis, pts, lap) = match which {
                0 => ("nwse", vec![nw, se], lap_p),
                1 => ("nesw", vec![ne, sw], lap_n),
                _ => ("tie", vec![nw, se, ne, sw], lap_p),
            };
            out[2 - here] = HaChannel { how: "diag", axis, cl: [cl_p, cl_n], pts, lap, calc: clamp(v) };
        }
        Some(out)
    }

    /// Compares `ha_explain` with the library's demosaic output on `samples`
    /// random interior photosites. Returns (photosites checked, mismatches).
    pub fn check_ha(&self, samples: u32) -> (u32, u32) {
        let Some(cam) = &self.cam else { return (0, 0) };
        let g = &self.geo;
        if g.raw_w < 5 || g.raw_h < 5 {
            return (0, 0);
        }
        let mut seed: u64 = 0xD1B5_4A32_D192_ED03;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let (mut checked, mut bad) = (0, 0);
        for _ in 0..samples {
            let rx = 2 + (next() % u64::from(g.raw_w - 4)) as u32;
            let ry = 2 + (next() % u64::from(g.raw_h - 4)) as u32;
            let Some(ha) = self.ha_explain(rx, ry) else { continue };
            let i = (ry as usize) * (g.raw_w as usize) + rx as usize;
            checked += 1;
            if (0..3).any(|c| ha[c].calc != i32::from(cam[i * 3 + c])) {
                bad += 1;
            }
        }
        (checked, bad)
    }
}

/// JSON for one channel, for the trace.
pub fn channel_json(c: &HaChannel) -> String {
    let pts: Vec<String> = c.pts.iter().map(i32::to_string).collect();
    format!(
        "{{\"how\":\"{}\",\"axis\":\"{}\",\"cl\":[{},{}],\"pts\":[{}],\"lap\":{},\"calc\":{}}}",
        c.how,
        c.axis,
        c.cl[0],
        c.cl[1],
        pts.join(","),
        c.lap,
        c.calc
    )
}
