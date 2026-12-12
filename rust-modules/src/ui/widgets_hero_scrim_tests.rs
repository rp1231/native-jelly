//! The hero's shade (`nj_gfx::gfx::shade`, built by `landing_hero::detail_shade` and Home's
//! backdrop) and the legibility it promises the copy drawn straight on the artwork.

use super::test_support::*;
use super::*;
use crate::ui::consts::{MARGIN_X, SCR_H, SCR_W};
use crate::ui::landing_hero::{detail_shade, PREVIEW_FIELD};
use nj_gfx::gfx::shade::Vignette;

const PANEL: [f32; 4] = [0.0, 0.0, SCR_W, SCR_H];

/// The weakest contrast `ink` gets over a text box, sampled through `shade` on a 17x5 grid.
fn worst(shade: Vignette, ink: [f32; 4], art: f32, (x0, x1): (f32, f32), (y0, y1): (f32, f32)) -> (f32, f32, f32) {
    let mut w = (f32::INFINITY, x0, y0);
    for ix in 0..=16 {
        for iy in 0..=4 {
            let (x, y) = (x0 + (x1 - x0) * ix as f32 / 16.0, y0 + (y1 - y0) * iy as f32 / 4.0);
            let c = contrast_over_art(ink, art, shade.alpha(PANEL, x, y));
            if c < w.0 {
                w = (c, x, y);
            }
        }
    }
    w
}

/// **"Is the hero readable" as an assertion instead of a judgement on a television.**
///
/// Every line of hero copy either screen draws over artwork, graded where the line STARTS (the
/// left column's margin; the right-aligned people column's right edge) through the very shade the
/// screen draws, against a bright backdrop (encoded 0.85, a highlight brighter than essentially any
/// fanart pixel) and a blown-white one, at the floors the wedge was held to: 3:1 and 2.5:1.
///
/// What the vignette gave up, on purpose: it is a radial field that opens toward the picture's
/// upper right (Plyn's "airy" look), so the far END of a long line is lighter than its start —
/// Home's 660 px column ends at ~0.09 of shade on the title row, where the old wedge carried
/// ~0.45. The ys are read from the screens' own layout arithmetic, so a layout change updates
/// this contract rather than silently invalidating it.
#[test]
fn the_hero_text_reads_over_bright_artwork() {
    let hc = crate::ui::detail_layout::hero_chain(76.0, true, &crate::ui::fixture::FixtureMeasure);
    let band = crate::ui::hero_logo::band_h(crate::ui::hero_logo::LogoRung::Hero);
    let people_r = SCR_W - MARGIN_X;
    // (label, x, y, ink)
    let rows: [(&str, f32, f32, [f32; 4]); 8] = [
        ("home title", MARGIN_X, home_title_cap_top(), theme::TEXT_PRIMARY),
        ("home kicker", MARGIN_X, home_title_band_top() + band + theme::space::MD, theme::TEXT_SECONDARY),
        ("home synopsis", MARGIN_X, crate::ui::landing_hero::TEXT_BOTTOM - home_syn_h(), theme::TEXT_READING),
        ("detail title", MARGIN_X, detail_title_cap_top(), theme::TEXT_PRIMARY),
        ("detail meta", MARGIN_X, hc.meta_y, theme::TEXT_SECONDARY),
        ("detail synopsis", MARGIN_X, hc.syn_y, theme::TEXT_READING),
        ("detail facts", MARGIN_X, hc.facts_y, crate::ui::detail_layout::FACTS_INK),
        (
            "detail people (bottom line)",
            people_r,
            hc.btn_y + StatusOverlay::CTRL_H - crate::ui::detail_layout::PEOPLE_LEAD,
            crate::ui::detail_layout::PEOPLE_INK,
        ),
    ];
    let home = Vignette::at_strength(1.0);
    let detail = detail_shade(1.0, 1.0, 1.0, 0.0);
    for (label, x, y, ink) in rows {
        let shade = if label.starts_with("home") { home } else { detail };
        let alpha = shade.alpha(PANEL, x, y);
        for (art, floor) in [(0.85f32, 3.0f32), (1.0, 2.5)] {
            let c = contrast_over_art(ink, art, alpha);
            assert!(c >= floor, "{label} at ({x},{y}) over art {art}: {c:.2}:1, under {floor}:1 (shade {alpha:.3})");
        }
    }
    // The picture's upper right stays bare on both screens: the look's other half.
    assert_eq!(home.alpha(PANEL, SCR_W * 0.667, 200.0), 0.0);
    assert_eq!(detail.alpha(PANEL, SCR_W * 0.667, 200.0), 0.0);

    // Video-bound rows: the compact logo in its corner and the synopsis that stays through
    // background autoplay, under the trailer shape at the raised field.
    let preview = detail_shade(1.0, PREVIEW_FIELD, 1.0, 1.0);
    let corner = (
        crate::ui::detail_layout::PREVIEW_LOGO_X,
        crate::ui::detail_layout::PREVIEW_LOGO_X + crate::ui::detail_layout::PREVIEW_LOGO_MAX_W,
    );
    let span = (
        crate::ui::detail_layout::PREVIEW_LOGO_Y,
        crate::ui::detail_layout::PREVIEW_LOGO_Y + crate::ui::hero_logo::band_h(crate::ui::hero_logo::LogoRung::Compact),
    );
    let syn_y = crate::ui::detail_layout::hero_chain(34.0, false, &crate::ui::fixture::FixtureMeasure).syn_y;
    for (art, floor) in [(0.85f32, 3.0f32), (1.0, 2.5)] {
        let (c, x, y) = worst(preview, theme::TEXT_PRIMARY, art, corner, span);
        assert!(c >= floor, "the compact logo over art {art}: {c:.2}:1 at ({x},{y}), under {floor}:1");
        let (c, x, y) = worst(preview, theme::TEXT_READING, art, (MARGIN_X, MARGIN_X), (syn_y, syn_y + 34.0));
        assert!(c >= floor, "the preview synopsis over art {art}: {c:.2}:1 at ({x},{y}), under {floor}:1");
    }
}

/// **Detail's shade moves continuously into the trailer shape** as the title travels to its
/// compact corner (`logo_progress` 0 to 1): the radial vignette fades out, the band the title
/// vacated lightens monotonically to bare art, a full-width top band rises behind the compact
/// title, and the bottom fade reaches up behind the copy that stays.
#[test]
fn the_trailer_shade_clears_the_space_left_by_the_title() {
    let rest = detail_shade(1.0, 1.0, 1.0, 0.0);
    assert!(rest.alpha(PANEL, 400.0, 480.0) > 0.3, "the rest vignette supports the title band");
    let mut previous = detail_shade(1.0, PREVIEW_FIELD, 1.0, 0.0).alpha(PANEL, 400.0, 480.0);
    for t in [0.25, 0.5, 0.75, 1.0] {
        let a = detail_shade(1.0, PREVIEW_FIELD, 1.0, t).alpha(PANEL, 400.0, 480.0);
        assert!(a <= previous, "the vacated title band lightens as the logo moves ({previous} -> {a})");
        previous = a;
    }
    let preview = detail_shade(1.0, PREVIEW_FIELD, 1.0, 1.0);
    for y in [260.0, 360.0, 480.0, 520.0] {
        assert_eq!(preview.alpha(PANEL, 400.0, y), 0.0, "the gap under the compact logo at y={y}");
    }
    let logo = preview.alpha(PANEL, 300.0, 85.0);
    for x in [0.0, 576.0, 960.0, SCR_W] {
        assert_eq!(preview.alpha(PANEL, x, 85.0), logo, "the top band has no patch behind the logo");
    }
    assert!((0.4..0.65).contains(&logo), "the band supports the compact logo without a dark slab: {logo}");
    assert!(preview.alpha(PANEL, 1200.0, 700.0) > 0.6, "the lower copy keeps its shade");
}

/// The shade belongs to the hero: it leaves as the page scrolls the hero away, and full-trailer
/// mode (both preview scalars eased to 0) clears it entirely.
#[test]
fn the_detail_shade_leaves_with_the_hero() {
    for t in [0.0, 1.0] {
        assert!(detail_shade(0.0, 1.0, 1.0, t).is_none(), "t={t}: a scrolled-away hero has no shade");
        assert!(detail_shade(1.0, 0.0, 0.0, t).is_none(), "t={t}: full-trailer mode has none");
        let half = detail_shade(0.5, 1.0, 1.0, t).alpha(PANEL, 96.0, 900.0);
        assert!(half > 0.0 && half < detail_shade(1.0, 1.0, 1.0, t).alpha(PANEL, 96.0, 900.0));
    }
}
