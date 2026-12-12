//! **The hero's shade: a bottom fade and a radial vignette of one ink, evaluated per vertex.**
//!
//! A hero sets its copy straight on a full-bleed photograph, and the shade is what buys that copy
//! its contrast. The look is Plyn's (#1568, #1633, #1705, #1709): the panel darkened toward its foot
//! and around a radial vignette centred above the hero's right third, composited
//! `1 - (1 - bottom) * (1 - radial)`, so the left copy column and the bottom strip carry the shade
//! while the upper-right of the picture — the side the composition is usually about — stays bare.
//!
//! * **bottom fade**: 0 above the lowest `bottom_top` of the panel ([`BOTTOM_TOP`] at rest), rising
//!   to `bottom_gain` at its foot — linearly at rest, bending toward `1 - t^4` (`bottom_curve`) so
//!   a fade that reaches higher holds its dark up behind the copy and lets go only near its top;
//! * **radial vignette**: `smoothstep(0.30, 0.95, r)` of `r = |p - c| / (0.85 * max(w, h))`
//!   around `c = (0.667 * w, 0)`, times `radial_gain`, times a top weight that rises from 0.5 at the
//!   panel's top to 1 at 0.6 of its height (`smoothstep`), lighter up where the top chrome is;
//! * **top band** (optional): `peak * (1 - smoothstep(start, end, y))`, full width — Detail's
//!   compact title while a trailer plays — composited with the rest the same way.
//!
//! **One field, two evaluators.** `shaders/vs_ambient.vert` evaluates it per VERTEX of the field
//! mesh (`gfx::field_mesh`) from the five `vec4`s [`Vignette::uniforms`] packs, and the fragment
//! reads one interpolated alpha — no fragment arithmetic for it. [`field_alpha`] is the shader's
//! arithmetic on the CPU, term for term, on the very values the shader is handed: the legibility
//! contract is graded on it, and `gfx.rs`'s mesh test walks the real mesh against it.

use super::Rect;

/// The five `vec4`s of `vs_ambient.vert`'s `u_sc` (see [`Vignette::uniforms`]).
pub type Uniforms = [[f32; 4]; 5];

/// The bottom fade's reach up from the panel's foot at rest, as a fraction of the panel's height.
pub const BOTTOM_TOP: f32 = 0.25;
/// The bottom fade's alpha at the panel's foot, at full strength.
pub const BOTTOM_GAIN: f32 = 0.55;
/// The radial vignette's alpha where it is held, at full strength.
pub const RADIAL_GAIN: f32 = 0.80;
/// The radial centre, as a fraction of the panel's width (it sits on the panel's top edge).
const CENTER_X: f32 = 0.667;
/// The radial reach, as a fraction of the panel's longer side.
const RADIUS: f32 = 0.85;
/// The radial smoothstep's two edges, in units of the reach: bare art inside 0.30.
const RADIAL_RANGE: [f32; 2] = [0.30, 0.95];
/// The top weight's smoothstep, in panel-height fractions, and the weight it runs between.
const TOP_RISE: [f32; 2] = [0.0, 0.6];
const TOP_MIX: [f32; 2] = [0.5, 1.0];

/// **How many cells a side a shaded draw is cut into** ([`Vignette::cells`]). The vertex shader
/// evaluates the shade per vertex of the 16x16 field mesh and a triangle interpolates linearly
/// between them; over one whole panel that is ~3 8-bit codes from the closed form under the
/// vignette's shoulder, and over 2x2 cells, cut again at the bottom fade's top, it is under two
/// (`gfx.rs`'s mesh test).
pub const CELLS: usize = 2;

/// No shade: what a wash draw that carries none hands the shader (every smoothstep's edges stay
/// ordered, every gain is 0).
pub const NO_SHADE: Uniforms = Vignette::NONE.uniforms([0.0, 0.0, 1.0, 1.0], 0.0);

/// `rect` cut into `n`x`n` cells whose shared edges are the SAME float (each edge is computed once,
/// from the same expression, for both cells beside it), so the rasteriser fills them with neither a
/// crack nor a doubled row.
pub fn tiles(rect: Rect, n: usize) -> impl Iterator<Item = Rect> {
    let edge = move |origin: f32, span: f32, i: usize| origin + span * (i as f32 / n as f32);
    (0..n).flat_map(move |j| {
        (0..n).map(move |i| {
            let (x, y) = (edge(rect.x, rect.w, i), edge(rect.y, rect.h, j));
            Rect::new(x, y, edge(rect.x, rect.w, i + 1) - x, edge(rect.y, rect.h, j + 1) - y)
        })
    })
}

/// **A hero's shade.** Geometry of the vignette is fixed (the consts above); the screen chooses how
/// dark, how far up the bottom fade reaches and how it bends, and whether a top band joins it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vignette {
    bottom_top: f32,
    bottom_gain: f32,
    bottom_curve: f32,
    radial_gain: f32,
    /// `([start, end] as fractions of the panel's height, peak)`.
    top: Option<([f32; 2], f32)>,
}

impl Vignette {
    /// No shade at all.
    pub const NONE: Vignette =
        Vignette { bottom_top: BOTTOM_TOP, bottom_gain: 0.0, bottom_curve: 0.0, radial_gain: 0.0, top: None };

    /// The rest shade at `strength` (held to `0..=1`): both gains times it.
    pub fn at_strength(strength: f32) -> Vignette {
        let k = strength.clamp(0.0, 1.0);
        Vignette::custom(BOTTOM_TOP, BOTTOM_GAIN * k, 0.0, RADIAL_GAIN * k, None)
    }

    /// The shade with every knob explicit: the bottom fade's reach (a fraction of the panel's
    /// height) and gain, its curve (0 linear, 1 quartic), the radial gain, and an optional top band
    /// (`[start, end]` as fractions of the panel's height, and its peak). Gains are held to `0..=1`.
    pub fn custom(
        bottom_top: f32,
        bottom_gain: f32,
        bottom_curve: f32,
        radial_gain: f32,
        top: Option<([f32; 2], f32)>,
    ) -> Vignette {
        Vignette {
            bottom_top: bottom_top.max(1e-4),
            bottom_gain: bottom_gain.clamp(0.0, 1.0),
            bottom_curve: bottom_curve.clamp(0.0, 1.0),
            radial_gain: radial_gain.clamp(0.0, 1.0),
            top: top.filter(|&([s, e], peak)| peak > 0.0 && e > s).map(|(r, peak)| (r, peak.min(1.0))),
        }
    }

    /// True when it would darken nothing anywhere.
    pub fn is_none(self) -> bool {
        self.bottom_gain <= 0.0 && self.radial_gain <= 0.0 && self.top.is_none()
    }

    /// **The five `vec4`s `vs_ambient.vert`'s `u_sc` reads**, for the panel at `panel` (`x, y, w,
    /// h`, in the same pixels the draw's rect is in, so a translated or zoomed page carries its
    /// shade with it) and the draw's `gain` (the painter's alpha, which scales the whole field):
    ///
    /// | | x | y | z | w |
    /// |---|---|---|---|---|
    /// | 0 | panel top | 1 / panel height | 1 / bottom reach | bottom gain |
    /// | 1 | radial centre x | radial centre y | 1 / radial reach | radial gain |
    /// | 2 | radial edge 0 | radial edge 1 | top weight at the top | top weight held |
    /// | 3 | top rise edge 0 | top rise edge 1 | bottom curve | — |
    /// | 4 | top band start | top band end | top band peak | the draw's gain |
    pub const fn uniforms(self, panel: [f32; 4], gain: f32) -> Uniforms {
        let [x, y, w, h] = panel;
        let (w, h) = (w.max(1.0), h.max(1.0));
        let band = match self.top {
            Some(([s, e], peak)) => [y + s * h, y + e * h, peak, gain.clamp(0.0, 1.0)],
            None => [y, y + h, 0.0, gain.clamp(0.0, 1.0)],
        };
        [
            [y, 1.0 / h, 1.0 / self.bottom_top, self.bottom_gain],
            [x + CENTER_X * w, y, 1.0 / (RADIUS * w.max(h)), self.radial_gain],
            [RADIAL_RANGE[0], RADIAL_RANGE[1], TOP_MIX[0], TOP_MIX[1]],
            [TOP_RISE[0], TOP_RISE[1], self.bottom_curve, 0.0],
            band,
        ]
    }

    /// **`rect` cut into the cells a shaded draw is made of**: [`CELLS`]x[`CELLS`], with the rows
    /// cut once more where the bottom fade starts over `panel` — the field's one kink (its slope
    /// jumps from nothing to the fade's, steeply once the fade is curved), which a mesh row must not
    /// straddle. Every cell evaluates the field at absolute pixels and shared edges are the same
    /// float, so the cells meet exactly.
    pub fn cells(self, rect: Rect, panel: Rect) -> impl Iterator<Item = Rect> {
        let knee = panel.y + (1.0 - self.bottom_top).max(0.0) * panel.h;
        let bottom = rect.y + rect.h;
        let mut ys = [rect.y, rect.y + rect.h * 0.5, knee.clamp(rect.y, bottom), bottom];
        ys.sort_by(f32::total_cmp);
        let xs = std::array::from_fn::<f32, { CELLS + 1 }, _>(|i| rect.x + rect.w * (i as f32 / CELLS as f32));
        (0..3).filter(move |&j| ys[j + 1] > ys[j]).flat_map(move |j| {
            (0..CELLS).map(move |i| Rect::new(xs[i], ys[j], xs[i + 1] - xs[i], ys[j + 1] - ys[j]))
        })
    }

    /// The shade's alpha at `(x, y)` over the panel at `panel`, at full draw gain.
    pub fn alpha(self, panel: [f32; 4], x: f32, y: f32) -> f32 {
        field_alpha(&self.uniforms(panel, 1.0), x, y)
    }
}

/// GLSL's `smoothstep`, which is what the shader calls.
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// **The shade's alpha at `(x, y)` from the uniforms the shader is handed** — `vs_ambient.vert`'s
/// `shade_alpha`, term for term. If the two ever disagree, this is the one the tests grade, so the
/// shader is the bug.
pub fn field_alpha(u: &Uniforms, x: f32, y: f32) -> f32 {
    let v = ((y - u[0][0]) * u[0][1]).clamp(0.0, 1.0);
    let bt = ((1.0 - v) * u[0][2]).clamp(0.0, 1.0);
    let bt2 = bt * bt;
    let bottom = (1.0 - (bt + (bt2 * bt2 - bt) * u[3][2])) * u[0][3];
    let (dx, dy) = (x - u[1][0], y - u[1][1]);
    let r = (dx * dx + dy * dy).sqrt() * u[1][2];
    let top = u[2][2] + (u[2][3] - u[2][2]) * smoothstep(u[3][0], u[3][1], v);
    let radial = smoothstep(u[2][0], u[2][1], r) * u[1][3] * top;
    let band = u[4][2] * (1.0 - smoothstep(u[4][0], u[4][1], y));
    (1.0 - (1.0 - bottom) * (1.0 - radial) * (1.0 - band)).clamp(0.0, 1.0) * u[4][3]
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANEL: [f32; 4] = [0.0, 0.0, 1920.0, 1080.0];

    /// Worked by hand from the shape (bottom 0.55, radial 0.80 held, top weight 1 at the foot):
    /// the bottom-left corner is `1 - 0.45 * 0.20`; the radial centre is bare art.
    #[test]
    fn the_shade_is_dark_at_the_foot_left_and_bare_up_right() {
        let s = Vignette::at_strength(1.0);
        assert!((s.alpha(PANEL, 0.0, 1080.0) - 0.91).abs() < 1e-4, "{}", s.alpha(PANEL, 0.0, 1080.0));
        assert_eq!(s.alpha(PANEL, 0.667 * 1920.0, 0.0), 0.0, "the radial centre");
        assert_eq!(s.alpha(PANEL, 0.667 * 1920.0, 200.0), 0.0, "the upper-right stays clear");
        // the bottom-right corner: bottom 0.55 under a radial 0.81 of the way in (0.8418)
        assert!((s.alpha(PANEL, 1920.0, 1080.0) - 0.8418).abs() < 1e-3);
        // the hero's copy column, left: well into the vignette
        assert!(s.alpha(PANEL, 90.0, 479.0) > 0.6);
        // …and the shade falls away to the right along the same line
        assert!(s.alpha(PANEL, 750.0, 479.0) < s.alpha(PANEL, 90.0, 479.0));
    }

    /// It is the hero's: it scales with strength, is nothing at 0 or below, and saturates.
    #[test]
    fn the_shade_fades_with_its_strength() {
        for (x, y) in [(96.0, 600.0), (0.0, 1012.0), (960.0, 1000.0)] {
            let full = Vignette::at_strength(1.0).alpha(PANEL, x, y);
            let half = Vignette::at_strength(0.5).alpha(PANEL, x, y);
            assert!(half > 0.0 && half < full, "({x},{y}): {half} vs {full}");
            assert_eq!(Vignette::at_strength(0.0).alpha(PANEL, x, y), 0.0);
            assert_eq!(Vignette::at_strength(-1.0).alpha(PANEL, x, y), 0.0);
        }
        assert!(Vignette::at_strength(0.0).is_none() && Vignette::NONE.is_none());
        assert!(!Vignette::at_strength(0.1).is_none());
        assert_eq!(Vignette::at_strength(9.0), Vignette::at_strength(1.0), "strength saturates at 1");
        // the draw's gain scales the whole field
        let u = Vignette::at_strength(1.0).uniforms(PANEL, 0.5);
        assert!((field_alpha(&u, 0.0, 1080.0) - 0.455).abs() < 1e-4);
    }

    /// The trailer-preview shape: a full-width top band behind the compact title (held across the
    /// whole width, gone below its end), and a bottom fade that reaches higher and bends quartic
    /// (`1 - t^4`), holding its dark up behind the copy before it lets go at its top.
    #[test]
    fn the_top_band_spans_the_width_and_the_curved_foot_stays_light_at_its_top() {
        let band = Vignette::custom(0.5, 0.86, 1.0, 0.0, Some(([20.0 / 1080.0, 245.0 / 1080.0], 0.45)));
        let at = |x, y| band.alpha(PANEL, x, y);
        for x in [0.0, 576.0, 960.0, 1920.0] {
            assert!((at(x, 10.0) - 0.45).abs() < 1e-5, "x={x}: the band is held above its start");
        }
        assert!(at(300.0, 175.0) < at(300.0, 85.0) && at(300.0, 85.0) < 0.45, "…and fades down");
        assert_eq!(at(300.0, 260.0), 0.0, "nothing between the band and the foot");
        assert!((at(300.0, 1080.0) - 0.86).abs() < 1e-5, "the foot reaches its gain");
        let linear = Vignette::custom(0.5, 0.86, 0.0, 0.0, None);
        assert!(at(300.0, 700.0) > linear.alpha(PANEL, 300.0, 700.0), "the curve holds its dark higher");
        assert_eq!(at(300.0, 540.0), 0.0, "…and still starts from nothing at its top");
        // with no band and no curve, `custom` is `at_strength`'s shape
        let rest = Vignette::custom(BOTTOM_TOP, BOTTOM_GAIN, 0.0, RADIAL_GAIN, None);
        assert_eq!(rest, Vignette::at_strength(1.0));
    }

    /// The cells tile their rect exactly once, on shared float edges, and the bottom fade's top —
    /// the field's kink — is always a cell edge, never inside one.
    #[test]
    fn the_cells_tile_the_rect_and_cut_at_the_foot() {
        let full = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        for (s, knee) in [(Vignette::at_strength(1.0), 810.0), (Vignette::custom(0.5, 0.86, 1.0, 0.0, None), 540.0)] {
            for r in [full, Rect::new(0.0, 600.0, 1920.0, 480.0), Rect::new(0.0, 0.0, 1920.0, 300.0)] {
                let cells: Vec<Rect> = s.cells(r, full).collect();
                let area: f32 = cells.iter().map(|c| c.w * c.h).sum();
                assert!((area - r.w * r.h).abs() < 1e-2, "{r:?}: {cells:?}");
                for c in &cells {
                    assert!(!(c.y < knee && knee < c.y + c.h), "{c:?} straddles the foot's top {knee}");
                }
                for a in &cells {
                    for b in &cells {
                        if a.x == b.x && a.y + a.h > b.y && a.y < b.y {
                            assert_eq!(a.y + a.h, b.y, "a crack or an overlap between {a:?} and {b:?}");
                        }
                    }
                }
            }
        }
    }

    /// The field belongs to the panel it is given: moved with a page, it lands where it did.
    #[test]
    fn the_shade_moves_with_its_panel() {
        let s = Vignette::at_strength(1.0);
        let moved = [300.0, -40.0, 1920.0, 1080.0];
        for (x, y) in [(90.0, 479.0), (1500.0, 900.0), (10.0, 1070.0)] {
            assert!((s.alpha(moved, x + 300.0, y - 40.0) - s.alpha(PANEL, x, y)).abs() < 1e-5);
        }
    }

    /// No edge anywhere: the steepest the field ever changes is well under what an eye reads as a
    /// line (a full-strength step across 400 px, times 1.6).
    #[test]
    fn the_shade_has_no_edge_anywhere() {
        let s = Vignette::at_strength(1.0);
        let limit = 1.6 * RADIAL_GAIN / 400.0;
        for y in (1..1080).step_by(6) {
            for x in (1..1920).step_by(6) {
                let (x, y) = (x as f32, y as f32);
                let gx = (s.alpha(PANEL, x + 1.0, y) - s.alpha(PANEL, x - 1.0, y)) * 0.5;
                let gy = (s.alpha(PANEL, x, y + 1.0) - s.alpha(PANEL, x, y - 1.0)) * 0.5;
                assert!((gx * gx + gy * gy).sqrt() <= limit, "an edge at ({x},{y})");
            }
        }
    }
}
