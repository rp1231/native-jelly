// Four-corner field vertex shader (pairs with fs_ambient.frag): the same unit -> pixel rect mapping
// as vs_src.vert, drawn over `gfx::field_mesh` (FIELD_N² cells) rather than one quad, and the WHOLE
// bilinear field `mix(mix(tl, tr, u), mix(bl, br, u), v)` evaluated here, per vertex.
//
// History, all measured on the television with the HWCNT vinstr profiler: the field was first three mixes
// per fragment (3.2M GPU cycles a frame for the hero's corner scrim alone, 2026-09-02); then the two
// horizontal mixes moved here as exact varyings over one quad, leaving one mix and three varyings
// per fragment. On the mesh a triangle's linear interpolation is within half an 8-bit code of the
// field (`gfx.rs`'s mesh test), so the fragment reads ONE varying and does no colour arithmetic:
// ~0.4M fewer cycles a frame for Home's full-screen wash (2026-09-19).
attribute vec2 a_pos;
uniform vec4 u_rect;
uniform vec2 u_screen;
#ifndef NJ_SHADE
uniform vec4 u_atl, u_atr, u_abr, u_abl;
#endif
varying vec4 v_col;
#ifdef NJ_DITHER_NC
// The dither tile's coordinate (`shaders/dither.glsl`, cost rule 4): target px / NOISE_DIM, linear
// in position, so interpolated exactly and never computed per fragment. Only the programs whose
// vertex source is built with `gfx::glsl_vs_dithered!` carry it.
varying highp vec2 v_dither_nc;
#endif
#if defined(NJ_WASH_INK) || defined(NJ_SHADE)
// THE HERO'S SHADE (`gfx::shade`): a bottom fade and a radial vignette of one ink, evaluated here
// per vertex of the mesh so the fragment does no arithmetic for it. `u_sc` is packed by
// `shade::Vignette::uniforms` — u_sc[0] = (panel top, 1/panel height, 1/the bottom fade's reach,
// its gain), u_sc[1] = (radial centre.xy, 1/its reach, its gain), u_sc[2] = (the radial
// smoothstep's two edges, the top weight from and to), u_sc[3] = (the top weight's smoothstep
// edges, the bottom fade's curve from linear to quartic, unused), u_sc[4] = (the top band's
// smoothstep edges in px, its peak, the draw's gain). The arithmetic is `shade::field_alpha`'s, term for term; the
// curve bends, so callers cut a draw into `shade::CELLS`² cells to keep the mesh within a code.
// Unshaded draws bind zero gains with valid smoothstep edges.
#ifndef NJ_ART_WASH
uniform vec3 u_ink;
#endif
uniform vec4 u_sc[5];
float shade_alpha(vec2 px) {
  float v = clamp((px.y - u_sc[0].x) * u_sc[0].y, 0.0, 1.0);
  float bt = clamp((1.0 - v) * u_sc[0].z, 0.0, 1.0);
  float bt2 = bt * bt;
  float bottom = (1.0 - mix(bt, bt2 * bt2, u_sc[3].z)) * u_sc[0].w;
  float r = length(px - u_sc[1].xy) * u_sc[1].z;
  float top = mix(u_sc[2].z, u_sc[2].w, smoothstep(u_sc[3].x, u_sc[3].y, v));
  float radial = smoothstep(u_sc[2].x, u_sc[2].y, r) * u_sc[1].w * top;
  float band = u_sc[4].z * (1.0 - smoothstep(u_sc[4].x, u_sc[4].y, px.y));
  return clamp(1.0 - (1.0 - bottom) * (1.0 - radial) * (1.0 - band), 0.0, 1.0) * u_sc[4].w;
}
#endif
#ifdef NJ_ART_WASH
// The shade goes OVER the art, so the art-wash fragment applies it: hand it the alpha.
varying float v_inka;
// The wash with a photograph dissolved INTO it (`fs_art_wash.frag`, `gfx::draw_art_wash`): the
// same field over the same mesh, also handing the fragment the photograph's texture coordinate.
// It is linear in position, so — like the noise coordinate — it interpolates exactly and the
// fragment does no arithmetic to find it.
uniform highp vec4 u_art;    // the art quad: (x, y, 1/w, 1/h) in authored pixels
uniform highp vec4 u_uvrect; // the texture window the quad samples: (u, v, du, dv)
varying highp vec2 v_cuv;
#endif
void main(){
  vec2 px = u_rect.xy + a_pos * u_rect.zw;
#ifdef NJ_SHADE
  // The shade as a blended layer of its own (`gfx::draw_shade`): one ink at the shade's alpha.
  v_col = vec4(u_ink, shade_alpha(px));
#else
  v_col = mix(mix(u_atl, u_atr, a_pos.x), mix(u_abl, u_abr, a_pos.x), a_pos.y);
#endif
#ifdef NJ_DITHER_NC
  v_dither_nc = px * (1.0 / 256.0);
#endif
#ifdef NJ_WASH_INK
  // The shade ON the wash (`gfx::draw_ambient_inked`): the screen's hero shade laid over the field
  // in the same pass, which would otherwise be a full-width blended layer over the same pixels.
  float inka = shade_alpha(px);
#ifdef NJ_ART_WASH
  v_inka = inka;
#else
  v_col.rgb = mix(v_col.rgb, u_ink, inka);
#endif
#endif
#ifdef NJ_ART_WASH
  v_cuv = u_uvrect.xy + (px - u_art.xy) * u_art.zw * u_uvrect.zw;
#endif
  vec2 ndc = px / u_screen * 2.0 - 1.0;
  gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
}
