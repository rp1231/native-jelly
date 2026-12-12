//! `AmbientWash::draw_ground`'s geometry and algebra: the ONE-pass ground (wash, the photograph
//! dissolving over it, the atmospheric ramp over both) must be the layered picture, pixel for pixel
//! up to rounding. All pure — no GL — because a GLSL expression cannot be graded by `make check`;
//! these are the replicas the shaders are held to (`fs_art_wash.frag`, `vs_ambient.vert`).

use super::*;
use crate::ui::consts::{SCR_H, SCR_W};

/// The pixel rows a quad covers under the rasteriser's pixel-centre rule — what the layered path
/// actually painted, which is the thing the one-pass split has to reproduce.
fn rows(y: f32, h: f32) -> std::ops::Range<i32> {
    let first = (y - 0.5).ceil() as i32;
    let end = (y + h - 0.5).ceil() as i32;
    first..end.max(first)
}

/// The hero's art at a dive position, exactly as Home lays it out (`art_rect`: the panel lifted by
/// `snap * (SCR_H - 120)`, covered by a 16:9 picture).
fn hero_art_at(snap: f32) -> Rect {
    Rect::new(0.0, -snap * (SCR_H - 120.0), SCR_W, SCR_H).cover(1280.0, 720.0)
}

/// **The split tiles the wash exactly** — the overlap plus the bands are every pixel of `r` once:
/// no crack for the clear colour to show through, no row painted twice. And the overlap is
/// exactly the rows and columns the layered art quad covered, so the one-pass region neither
/// paints art where the layered path had only wash nor misses a row it had art on.
#[test]
fn the_one_pass_split_tiles_the_wash_and_covers_exactly_the_arts_pixels() {
    let r = Rect::FULL;
    let mut arts: Vec<Rect> = [0.0f32, 0.013, 0.2, 0.4517, 0.73, 0.9, 0.995]
        .iter()
        .map(|&s| hero_art_at(s))
        .collect();
    // A picture narrower than the panel, and one wholly inside it: every band gets exercised.
    arts.push(Rect::new(300.3, 120.7, 900.2, 600.1));
    arts.push(Rect::new(-40.0, 500.49, 800.0, 2000.0));
    for art in arts {
        let (over, bands) = art_wash_split(r, art).expect("the art reaches the panel");
        let mut hits = vec![0u8; (SCR_W as usize) * (SCR_H as usize)];
        let mut paint = |q: Rect| {
            for y in rows(q.y, q.h) {
                for x in rows(q.x, q.w) {
                    hits[y as usize * SCR_W as usize + x as usize] += 1;
                }
            }
        };
        paint(over);
        bands.into_iter().flatten().for_each(&mut paint);
        assert!(hits.iter().all(|&n| n == 1), "art {art:?}: a pixel painted {:?} times",
            hits.iter().find(|&&n| n != 1));
        // …and the one-pass region is exactly where the layered art rasterised on the panel.
        let clip = |v: std::ops::Range<i32>, hi: f32| v.start.max(0)..v.end.min(hi as i32);
        assert_eq!(rows(over.y, over.h), clip(rows(art.y, art.h), SCR_H), "art {art:?}: rows");
        assert_eq!(rows(over.x, over.w), clip(rows(art.x, art.w), SCR_W), "art {art:?}: columns");
        // Every edge on a whole pixel, so neighbours share identical vertices.
        for q in std::iter::once(over).chain(bands.into_iter().flatten()) {
            for v in [q.x, q.y, q.x + q.w, q.y + q.h] {
                assert_eq!(v, v.round(), "art {art:?}: edge {v} is not on a pixel boundary");
            }
        }
    }
    assert!(art_wash_split(r, Rect::new(0.0, -2000.0, SCR_W, 1000.0)).is_none(), "a miss is None");
}

/// The dive lifts the art off the bottom of the panel: from then on the wash below it is a band of
/// its own, and the overlap is the art's visible part — the two the dive draws every frame.
#[test]
fn mid_dive_the_art_keeps_the_top_and_the_wash_alone_has_the_foot() {
    let (over, bands) = art_wash_split(Rect::FULL, hero_art_at(0.5)).unwrap();
    assert_eq!((over.y, over.h), (0.0, 600.0));
    let q = |b: Option<Rect>| b.map(|b| (b.x, b.y, b.w, b.h));
    assert_eq!(bands.map(q), [None, Some((0.0, 600.0, SCR_W, SCR_H - 600.0)), None, None]);
}

#[test]
fn one_opaque_fragment_is_the_wash_the_art_and_the_shade_stacked() {
    let over = |dst: f32, src: f32, a: f32| dst * (1.0 - a) + src * a;
    let mix = |x: f32, y: f32, a: f32| x + (y - x) * a;
    let ink = theme::SCRIM_BLACK_INK[0];
    for wash in [0.0f32, 0.23, 1.0] {
        for art in [0.0f32, 0.62, 1.0] {
            for a in [0.0f32, 0.3, 0.97, 1.0] {
                for inka in [0.0f32, 0.18, 0.94] {
                    let layered = over(over(wash, art, a), ink, inka);
                    let one = mix(mix(wash, art, a), ink, inka);
                    assert!((one - layered).abs() < 1e-6, "wash {wash} art {art} a {a} ink {inka}");
                }
            }
        }
    }
}
