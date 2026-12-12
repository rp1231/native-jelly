//! Shared geometry and atmospheric curve for a bottom-anchored landing-page hero. Keeping these
//! pure lets the renderer, route narrative and legibility tests use one definition.

use super::{consts::SCR_H, theme};
use nj_gfx::gfx::shade::Vignette;

pub(crate) const TEXT_BOTTOM: f32 = 692.0;
pub(crate) const COL_W: f32 = 660.0;
/// How much a bound preview raises Detail's hero shade ([`detail_shade`]'s top band rises with it).
///
/// The player publishes the same number as `player::preview::PREVIEW_FIELD` (its `View::field` once
/// a picture is up). `player` may not name `ui` and `ui` may not name `player`, so each owns a copy
/// and `screens::detail`'s `preview_plane_tests` pin them equal.
pub(crate) const PREVIEW_FIELD: f32 = 1.35;

pub(crate) fn stack_top(title_h: f32, meta_h: f32, synopsis_h: f32) -> f32 {
    TEXT_BOTTOM - (title_h + theme::space::MD + meta_h + synopsis_h)
}

/// Where Detail's trailer-preview bottom fade starts: below the gap the title leaves, behind the
/// first lines of the copy that stays.
const PREVIEW_FOOT_TOP: f32 = 520.0;
/// The trailer-preview bottom fade's alpha at the panel's foot.
const PREVIEW_FOOT_A: f32 = 0.86;
/// The full-width top band behind the compact title while a trailer plays: its fade, in authored
/// px from the panel's top, and its peak at the rest field (it rises with the preview field).
const PREVIEW_TOP_Y: [f32; 2] = [20.0, 245.0];
const PREVIEW_TOP_A: f32 = 0.45;

/// **Detail's hero shade** (Plyn #1633/#1705, in `nj_gfx::gfx::shade`'s black vignette): at rest
/// (`logo_progress` 0) the same vignette as Home, and as the title travels to its compact corner
/// while a trailer plays it moves continuously into the trailer shape — the radial term fades
/// out, the bottom fade reaches up to [`PREVIEW_FOOT_TOP`] and bends toward `1 - t^4`, and a
/// full-width top band rises behind the compact title — so no `t` has a seam.
///
/// `visible` is the hero's scroll fade; `field` is the preview field (1 idle, [`PREVIEW_FIELD`]
/// once a picture is up, 0 in full-trailer mode) and `base` the bottom fade's own preview scalar
/// (1, or 0 in full-trailer mode): the two ease separately, as the wedge and the base ramp did.
pub(crate) fn detail_shade(visible: f32, field: f32, base: f32, logo_progress: f32) -> Vignette {
    use nj_gfx::gfx::shade::{BOTTOM_GAIN, BOTTOM_TOP, RADIAL_GAIN};
    let t = logo_progress.clamp(0.0, 1.0);
    let base = (visible * base).clamp(0.0, 1.0);
    let field = (visible * field).clamp(0.0, PREVIEW_FIELD);
    let strength = base.max(field.min(1.0));
    let preview_top = 1.0 - PREVIEW_FOOT_TOP / SCR_H;
    let bottom_top = BOTTOM_TOP + (preview_top - BOTTOM_TOP) * t;
    let bottom_peak = BOTTOM_GAIN + (PREVIEW_FOOT_A - BOTTOM_GAIN) * t;
    let bottom_gain = bottom_peak * base.max(field.min(1.0) * (1.0 - t));
    let radial_gain = RADIAL_GAIN * strength * (1.0 - t);
    let top = ([PREVIEW_TOP_Y[0] / SCR_H, PREVIEW_TOP_Y[1] / SCR_H], PREVIEW_TOP_A * field * t);
    Vignette::custom(bottom_top, bottom_gain, t, radial_gain, Some(top))
}
