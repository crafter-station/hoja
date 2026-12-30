import Foundation

/// Metal Shading Language shaders for Hoja.app.
///
/// The Slug Bézier outline evaluation shaders (`CalcRootCode`, `SolveHorizPoly`,
/// `SolveVertPoly`, `CalcBandLoc`, `CalcCoverage`, `SlugRender`) are ported to MSL
/// from Eric Lengyel's public-domain Slug reference shaders
/// (https://github.com/EricLengyel/Slug, SPDX-License-Identifier: MIT OR Apache-2.0,
/// Copyright 2017 Eric Lengyel; US Patent 10,373,352 dedicated to the public domain
/// March 17, 2026).
enum SlugShaderSource {
    static let metalSource: String = #"""
#include <metal_stdlib>
using namespace metal;

#define kLogBandTextureWidth 12

struct CameraUniforms {
    float2 pageOffset;
    float2 zoomScale;
    float  pxPerUnit;
    float  gammaInv;
    float  lineScaleY;
    float  lineAlpha;
    float4 paperColor;
    float4 inkColor;
    float  recolorMode; // 0.0 = Paper Light, 1.0 = Silver Point OKLab Dark, 2.0 = E Ink Carta, 3.0 = E Ink Kaleido
    uint   lodStride;
    float  focusFade;
    float  einkGrain;
    float4 einkTintScale;
    float4 einkParams;
};

struct DeskUniforms {
    float2 camPos;
    float2 halfViewWorld;
    float  pxPerUnit;
    float  recolorMode;
    float  gridOpacity;
    float  step0;
    float  step1;
    float  fade0;
    float  fade1;
    float  pad;
    float4 deskTintScale;
};

struct SlugGlyphMeta {
    float4 emBBox;
    float4 bandTransform;
    uint4  glyphData;
};

struct GlyphInstance {
    float4 mat;
    float2 origin;
    uint   glyphId;
    uint   rgba8;
};

struct RectInstance {
    float4 xywh;
    uint   rgba8;
    uint   flags;
    uint   pad0;
    uint   pad1;
};

struct LineRect {
    float4 xywh;
};

struct PageSheetGPU {
    float2 relPos;
    float2 size;
    uint   flags;
    uint   chapterIndex;
    float  highlight;
    float  dimAmount;
};

// ---------------------------------------------------------------------------
// sRGB <-> Linear <-> OKLab perceptual recoloring (matches hoja/src/recolor.rs)
// ---------------------------------------------------------------------------

inline float srgb_to_linear_c(float c) {
    return (c <= 0.04045) ? (c / 12.92) : pow((c + 0.055) / 1.055, 2.4);
}

inline float3 unpack_linear_rgb(uint rgba8, thread float &outAlpha) {
    float r = float(rgba8 & 0xFFu) / 255.0;
    float g = float((rgba8 >> 8u) & 0xFFu) / 255.0;
    float b = float((rgba8 >> 16u) & 0xFFu) / 255.0;
    outAlpha = float((rgba8 >> 24u) & 0xFFu) / 255.0;
    return float3(srgb_to_linear_c(r), srgb_to_linear_c(g), srgb_to_linear_c(b));
}

inline float3 linear_to_oklab(float3 c) {
    float l = 0.4122214708 * c.r + 0.5363325363 * c.g + 0.0514459929 * c.b;
    float m = 0.2119034982 * c.r + 0.6806995451 * c.g + 0.1073969566 * c.b;
    float s = 0.0883024619 * c.r + 0.2817188376 * c.g + 0.6299787005 * c.b;
    float l_ = pow(max(l, 0.0), 1.0 / 3.0);
    float m_ = pow(max(m, 0.0), 1.0 / 3.0);
    float s_ = pow(max(s, 0.0), 1.0 / 3.0);
    return float3(
        0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_,
        1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_,
        0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_
    );
}

inline float3 oklab_to_linear(float3 lab) {
    float l_ = lab.x + 0.3963377774 * lab.y + 0.2158037573 * lab.z;
    float m_ = lab.x - 0.1055613458 * lab.y - 0.0638541728 * lab.z;
    float s_ = lab.x - 0.0894841775 * lab.y - 1.2914855480 * lab.z;
    float l = l_ * l_ * l_;
    float m = m_ * m_ * m_;
    float s = s_ * s_ * s_;
    return saturate(float3(
        +4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s
    ));
}

// ---------------------------------------------------------------------------
// E Ink Carta 1300 / Kaleido Color Virtual Reflectance Helpers
// ---------------------------------------------------------------------------

inline float eink_hash21(float2 p) {
    float3 p3 = fract(float3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

inline float eink_value_noise(float2 p) {
    float2 i = floor(p);
    float2 f = fract(p);
    float2 u = f * f * (3.0 - 2.0 * f);
    float a = eink_hash21(i);
    float b = eink_hash21(i + float2(1.0, 0.0));
    float c = eink_hash21(i + float2(0.0, 1.0));
    float d = eink_hash21(i + float2(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

/// Stationary page-anchored microcapsule + subtle cotton fiber modulation in [-1, +1].
/// Smoothly mip-attenuated by pxPerUnit so overview zooms never shimmer or alias.
inline float eink_paper_grain(float2 localPt, float pxPerUnit) {
    float mip = smoothstep(0.55, 2.2, pxPerUnit);
    if (mip <= 0.001) { return 0.0; }
    // ~0.42 pt electrophoretic microcapsule pitch + ~2.4 pt organic paper felt undulation.
    float fine = eink_hash21(floor(localPt * 2.35)) - 0.5;
    float fiber = eink_value_noise(localPt * 0.42) - 0.5;
    return (fine * 0.62 + fiber * 0.38) * 2.0 * mip;
}

/// Interleaved Gradient Noise (Jimenez 2014): deterministic quasi-blue-noise in [0, 1).
inline float eink_ign_noise(float2 fragPos) {
    return fract(52.9829189 * fract(dot(fragPos, float2(0.06711056, 0.00583715))));
}

inline float3 theme_recolor(float3 linRgb, constant CameraUniforms &cam) {
    float recolorMode = cam.recolorMode;
    if (recolorMode < 0.5) {
        // Warm paper mode: preserve exact PDF colors, gently warm pure black to press ink.
        float lum = dot(linRgb, float3(0.2126, 0.7152, 0.0722));
        return (lum < 0.01) ? float3(0.008, 0.008, 0.007) : linRgb;
    }
    if (recolorMode < 1.5) {
        // Silver Point Dark mode: OKLab lightness transfer preserving hue & chroma.
        float3 lab = linear_to_oklab(linRgb);
        float L_bg = 0.215;   // #1b1b1b page sheet in dark mode
        float L_ink = 0.885;  // #d8d8d6 Silver Point ink
        float L_new = mix(L_ink, L_bg, clamp(lab.x, 0.0, 1.0));
        float chroma = length(lab.yz);
        float boost = (chroma > 0.02) ? 1.08 : 1.0;
        return oklab_to_linear(float3(L_new, lab.y * boost, lab.z * boost));
    }
    float3 lab = linear_to_oklab(linRgb);
    float contrastExp = max(cam.einkParams.w, 0.5);
    float blackFloor = cam.einkTintScale.w;
    if (recolorMode < 2.5) {
        // E Ink Carta 1300 Monochrome: perceptual OKLab L -> linear reflectance with finite ink floor.
        float L = pow(clamp(lab.x, 0.0, 1.0), contrastExp);
        float y = L * L * L;
        float lifted = mix(blackFloor, 1.0, y);
        return cam.einkTintScale.rgb * lifted;
    }
    // E Ink Kaleido Color: muted CFA pigment chroma + gentle CFA darkening on saturated hues.
    float chromaScale = cam.einkParams.x;
    float c = length(lab.yz);
    float cfaDarken = 1.0 - min(c * 0.45, 0.14);
    float L = pow(clamp(lab.x * cfaDarken, 0.0, 1.0), contrastExp);
    float3 mapped = oklab_to_linear(float3(L, lab.y * chromaScale, lab.z * chromaScale));
    float3 lifted = mix(float3(blackFloor), float3(1.0), mapped);
    return cam.einkTintScale.rgb * lifted;
}

// ---------------------------------------------------------------------------
// Pass 0: Subtle Scale-Adaptive Spatial Dot-Grid Desk Background
// ---------------------------------------------------------------------------

struct DeskOut {
    float4 position [[position]];
    float2 worldPos;
};

vertex DeskOut desk_grid_vs(
    uint vid [[vertex_id]],
    constant DeskUniforms &d [[buffer(0)]]
) {
    float2 ndc = float2((vid == 1u) ? 3.0 : -1.0, (vid == 2u) ? 3.0 : -1.0);
    DeskOut out;
    out.position = float4(ndc, 0.0, 1.0);
    out.worldPos = d.camPos + float2(ndc.x * d.halfViewWorld.x, -ndc.y * d.halfViewWorld.y);
    return out;
}

fragment float4 desk_grid_fs(
    DeskOut in [[stage_in]],
    constant DeskUniforms &d [[buffer(0)]]
) {
    if (d.gridOpacity <= 0.001 || d.pxPerUnit <= 1e-6) {
        discard_fragment();
    }
    // Dual-octave parameters precomputed once per frame on CPU (zero per-pixel log2/exp2).
    float2 g0 = abs(fract(in.worldPos / d.step0 + 0.5) - 0.5) * (d.step0 * d.pxPerUnit);
    float2 g1 = abs(fract(in.worldPos / d.step1 + 0.5) - 0.5) * (d.step1 * d.pxPerUnit);

    float dotR = 1.45;
    float cov0 = (1.0 - smoothstep(dotR - 0.65, dotR + 0.65, length(g0))) * d.fade0;
    float cov1 = (1.0 - smoothstep(dotR - 0.65, dotR + 0.65, length(g1))) * d.fade1;
    float cov = max(cov0, cov1);
    if (cov <= 0.002) {
        discard_fragment();
    }

    float3 dotRgb;
    if (d.recolorMode >= 1.5) {
        dotRgb = d.deskTintScale.rgb * 0.42;
    } else if (d.recolorMode > 0.5) {
        dotRgb = float3(0.36, 0.36, 0.39);
    } else {
        dotRgb = float3(0.32, 0.30, 0.27);
    }
    float a = cov * d.gridOpacity;
    return float4(dotRgb * a, a);
}

// ---------------------------------------------------------------------------
// Pass 1: Instanced Page Sheets + Subtle Physical Drop Shadow
// ---------------------------------------------------------------------------

struct SheetOut {
    float4 position [[position]];
    float2 localPt;
    float2 pageSize;
    float  padPt;
    uint   flags     [[flat]];
    float  highlight [[flat]];
    float  dimAmount [[flat]];
};

vertex SheetOut page_sheet_vs(
    uint vid [[vertex_id]],
    uint iid [[instance_id]],
    constant CameraUniforms &cam [[buffer(0)]],
    device const PageSheetGPU *sheets [[buffer(1)]]
) {
    PageSheetGPU s = sheets[iid];
    // Render soft physical shadow only when page is large enough to appreciate it.
    float pxH = s.size.y * cam.pxPerUnit;
    float pad = (pxH > 320.0) ? min(18.0, 14.0 / max(cam.pxPerUnit * 0.15, 0.5)) : 0.0;

    float2 uv = float2((vid & 1) ? 1.0 : 0.0, (vid & 2) ? 1.0 : 0.0);
    float2 localPt = mix(float2(-pad), s.size + float2(pad), uv);
    float2 p = s.relPos + localPt;

    SheetOut out;
    out.position = float4(p * cam.zoomScale, 0.0, 1.0);
    out.localPt = localPt;
    out.pageSize = s.size;
    out.padPt = pad;
    out.flags = s.flags;
    out.highlight = s.highlight;
    out.dimAmount = s.dimAmount;
    return out;
}

fragment float4 page_sheet_fs(
    SheetOut in [[stage_in]],
    constant CameraUniforms &cam [[buffer(0)]]
) {
    // Signed distance to page box in page-pt units (negative inside).
    float2 d = max(float2(-in.localPt.x, -in.localPt.y),
                   float2(in.localPt.x - in.pageSize.x, in.localPt.y - in.pageSize.y));
    float outside = length(max(d, 0.0));
    float pxDist = outside * cam.pxPerUnit;

    if (outside <= 0.0) {
        bool isEInk = (cam.recolorMode >= 1.5);
        bool isDark = (!isEInk && cam.recolorMode > 0.5);
        float3 col = cam.paperColor.rgb;
        if (isEInk && cam.einkGrain > 0.001) {
            float g = eink_paper_grain(in.localPt, cam.pxPerUnit);
            col *= (1.0 + g * cam.einkGrain * 0.032);
        }
        if (in.dimAmount > 0.001) {
            float3 deskCol = isEInk
                ? (cam.paperColor.rgb * cam.einkParams.z)
                : (isDark ? float3(0.011, 0.011, 0.012) : float3(0.825, 0.818, 0.785));
            col = mix(col, deskCol, saturate(in.dimAmount) * 0.42);
        }
        // Subtle 1px inner border at all zooms.
        float edgePt = min(min(in.localPt.x, in.pageSize.x - in.localPt.x),
                           min(in.localPt.y, in.pageSize.y - in.localPt.y));
        float edgePx = edgePt * cam.pxPerUnit;
        float borderMix = 1.0 - smoothstep(0.0, 1.25, edgePx);
        float3 borderCol = isEInk
            ? (cam.paperColor.rgb * 0.62)
            : (isDark ? float3(0.065, 0.065, 0.068) : float3(0.68, 0.66, 0.61));
        col = mix(col, borderCol, borderMix * (0.55 - saturate(in.dimAmount) * 0.25));

        // Chapter-start accent ribbon: visible in Overview / Mid-Zoom, fades completely in Reading view.
        if ((in.flags & 2u) != 0u && in.localPt.y < 10.0) {
            float pagePxH = in.pageSize.y * cam.pxPerUnit;
            float ribbonFade = 1.0 - smoothstep(160.0, 340.0, pagePxH);
            if (ribbonFade > 0.01) {
                float3 accent;
                if (isEInk) {
                    accent = (cam.recolorMode < 2.5)
                        ? (cam.einkTintScale.rgb * 0.26)
                        : (cam.einkTintScale.rgb * float3(0.56, 0.34, 0.22));
                } else {
                    accent = isDark ? float3(0.82, 0.34, 0.14) : float3(0.88, 0.28, 0.08);
                }
                col = mix(col, accent, 0.82 * ribbonFade);
            }
        }

        // Current-page / hovered-tick / search-hit highlight frame (crisp in Overview & Contact Sheet).
        if (in.highlight > 0.01) {
            float pagePxH = in.pageSize.y * cam.pxPerUnit;
            float borderW = (pagePxH < 120.0) ? 3.2 : (pagePxH < 360.0 ? 4.5 : 5.0);
            if (edgePx < borderW) {
                float3 glow;
                if (isEInk) {
                    if (cam.recolorMode < 2.5) {
                        glow = (in.highlight < 0.78)
                            ? (cam.einkTintScale.rgb * 0.36)
                            : (cam.einkTintScale.rgb * 0.16);
                    } else {
                        glow = (in.highlight < 0.78)
                            ? (cam.einkTintScale.rgb * float3(0.32, 0.56, 0.44))
                            : (cam.einkTintScale.rgb * float3(0.68, 0.36, 0.20));
                    }
                } else {
                    // Hover preview highlight (~0.55) uses crisp mint/sky glow; current/active (1.0) uses warm Hoja orange.
                    glow = (in.highlight < 0.78)
                        ? (isDark ? float3(0.32, 0.78, 0.58) : float3(0.14, 0.60, 0.42))
                        : float3(0.95, 0.42, 0.10);
                }
                float strength = (in.highlight < 0.78) ? 0.92 : (in.highlight * 0.92);
                col = mix(col, glow, strength);
            }
        }
        return float4(col, 1.0);
    }

    // Soft drop shadow outside the page box.
    if (in.padPt <= 0.0) {
        discard_fragment();
    }
    bool isEInkShadow = (cam.recolorMode >= 1.5);
    bool isDarkShadow = (!isEInkShadow && cam.recolorMode > 0.5);
    float shadowOffset = isEInkShadow ? 2.5 : 4.0;
    float2 sd = max(float2(-(in.localPt.x), -(in.localPt.y - shadowOffset)),
                    float2(in.localPt.x - in.pageSize.x, (in.localPt.y - shadowOffset) - in.pageSize.y));
    float sdist = length(max(sd, 0.0));
    float shadowStrength = isEInkShadow ? 0.12 : (isDarkShadow ? 0.35 : 0.16);
    float a = exp(-sdist * (isEInkShadow ? 0.34 : 0.28)) * shadowStrength;
    a *= 1.0 - smoothstep(in.padPt * 0.6, in.padPt, outside);
    a *= (1.0 - saturate(in.dimAmount) * 0.55);
    if (a < 0.002 && pxDist > 1.5) {
        discard_fragment();
    }
    return float4(0.0, 0.0, 0.0, a);
}

// ---------------------------------------------------------------------------
// Pass 2: Tier-0 / Tier-1 Full-Board Typography Line Silhouettes (1 Draw Call!)
// ---------------------------------------------------------------------------

struct LineOut {
    float4 position [[position]];
    float4 color    [[flat]];
};

vertex LineOut line_lod_vs(
    uint vid [[vertex_id]],
    uint iid [[instance_id]],
    constant CameraUniforms &cam [[buffer(0)]],
    device const LineRect *lines [[buffer(1)]],
    device const uint *linePageIds [[buffer(2)]],
    device const float2 *pageRelOrigins [[buffer(3)]]
) {
    LineOut out;
    uint lineIdx = iid * max(cam.lodStride, 1u);
    uint pageIdx = linePageIds[lineIdx];
    float2 rel = pageRelOrigins[pageIdx];
    // Sentinel (> 1e18) means page is off-screen or rendered with full Slug Tier-2.
    if (rel.x > 1e18) {
        out.position = float4(-2.0, -2.0, 0.0, 1.0);
        out.color = float4(0.0);
        return out;
    }

    LineRect lr = lines[lineIdx];
    float2 uv = float2((vid & 1) ? 1.0 : 0.0, (vid & 2) ? 1.0 : 0.0);
    float h = max(lr.xywh.w * cam.lineScaleY, 1.0 / max(cam.pxPerUnit, 1e-4));
    float2 p = rel + lr.xywh.xy + float2(lr.xywh.z * uv.x, h * uv.y);

    out.position = float4(p * cam.zoomScale, 0.0, 1.0);
    float a = cam.lineAlpha;
    out.color = float4(cam.inkColor.rgb * a, a);
    return out;
}

fragment float4 line_lod_fs(LineOut in [[stage_in]]) {
    return in.color;
}

// ---------------------------------------------------------------------------
// Pass 3A: Vector Rules & Rectangles (Fraction Bars, Radical Overbars, Rules)
// ---------------------------------------------------------------------------

struct RectOut {
    float4 position [[position]];
    float4 color    [[flat]];
};

vertex RectOut rect_vs(
    uint vid [[vertex_id]],
    uint iid [[instance_id]],
    constant CameraUniforms &cam [[buffer(0)]],
    device const RectInstance *rects [[buffer(1)]]
) {
    RectInstance r = rects[iid];
    // Keep thin 0.4pt fraction bars crisp (minimum 0.75 drawable px).
    float minPt = 0.75 / max(cam.pxPerUnit, 1e-4);
    float2 sz = max(r.xywh.zw, float2(minPt));
    float2 center = r.xywh.xy + 0.5 * r.xywh.zw;
    float2 corner = float2((vid & 1) ? 0.5 : -0.5, (vid & 2) ? 0.5 : -0.5);
    float2 p = center + corner * sz;

    float alpha = 1.0;
    float3 rgb = theme_recolor(unpack_linear_rgb(r.rgba8, alpha), cam);
    alpha *= cam.focusFade;

    RectOut out;
    out.position = float4((p + cam.pageOffset) * cam.zoomScale, 0.0, 1.0);
    out.color = float4(rgb * alpha, alpha);
    return out;
}

fragment float4 rect_fs(RectOut in [[stage_in]]) {
    return in.color;
}

// ---------------------------------------------------------------------------
// Pass 3B: Eric Lengyel Slug GPU Bézier Curve Rendering (Tier-2, Infinite Zoom)
// ---------------------------------------------------------------------------

struct SlugOut {
    float4 position  [[position]];
    float2 em;
    float2 localPt;
    float4 color     [[flat]];
    float4 banding   [[flat]];
    uint4  glyphData [[flat]];
    float2 ppem      [[flat]];
};

vertex SlugOut slug_vs(
    uint vid [[vertex_id]],
    uint iid [[instance_id]],
    constant CameraUniforms &cam [[buffer(0)]],
    device const GlyphInstance *instances [[buffer(1)]],
    device const SlugGlyphMeta *catalog [[buffer(2)]]
) {
    GlyphInstance inst = instances[iid];
    SlugGlyphMeta meta = catalog[inst.glyphId];

    // Exact 2D orthographic em-space dynamic dilation (handles flips, italic shear, rotation).
    float a = inst.mat.x, b = inst.mat.y, c = inst.mat.z, d = inst.mat.w;
    float adet = max(abs(a * d - b * c), 1e-12);
    float lenAB = max(length(float2(a, b)), 1e-6);
    float lenCD = max(length(float2(c, d)), 1e-6);
    float h = 0.5 / max(cam.pxPerUnit, 1e-6);
    float2 pad = h * float2(lenCD, lenAB) / adet;

    float2 eC = 0.5 * (meta.emBBox.xy + meta.emBBox.zw);
    float2 eH = 0.5 * (meta.emBBox.zw - meta.emBBox.xy) + pad;

    // Fast glyph-level frustum cull in NDC (zero rasterizer work for off-screen glyphs at 1750% zoom).
    float2 pCenter = inst.origin + float2(a * eC.x + c * eC.y, b * eC.x + d * eC.y);
    float2 pHalf   = float2(abs(a) * eH.x + abs(c) * eH.y, abs(b) * eH.x + abs(d) * eH.y);
    float2 ndcC    = (pCenter + cam.pageOffset) * cam.zoomScale;
    float2 ndcH    = pHalf * abs(cam.zoomScale);
    SlugOut out;
    if (abs(ndcC.x) - ndcH.x > 1.02 || abs(ndcC.y) - ndcH.y > 1.02) {
        out.position = float4(-2.0, -2.0, 0.0, 1.0);
        out.em = float2(0.0);
        out.localPt = float2(0.0);
        out.color = float4(0.0);
        out.banding = float4(0.0);
        out.glyphData = uint4(0u);
        out.ppem = float2(1.0);
        return out;
    }

    float2 corner = float2((vid & 1) ? 1.0 : -1.0, (vid & 2) ? 1.0 : -1.0);
    float2 e = eC + corner * eH;
    float2 p = inst.origin + float2(a * e.x + c * e.y, b * e.x + d * e.y);

    float alpha = 1.0;
    float3 rgb = theme_recolor(unpack_linear_rgb(inst.rgba8, alpha), cam);

    out.position = float4((p + cam.pageOffset) * cam.zoomScale, 0.0, 1.0);
    out.em = e;
    out.localPt = p;
    out.color = float4(rgb, alpha);
    out.banding = meta.bandTransform;
    out.glyphData = meta.glyphData;
    out.ppem = cam.pxPerUnit * adet / float2(lenCD, lenAB);
    return out;
}

inline uint CalcRootCode(float y1, float y2, float y3) {
    uint i1 = as_type<uint>(y1) >> 31u;
    uint i2 = as_type<uint>(y2) >> 30u;
    uint i3 = as_type<uint>(y3) >> 29u;
    uint shift = (i2 & 2u) | (i1 & ~2u);
    shift = (i3 & 4u) | (shift & ~4u);
    return ((0x2E74u >> shift) & 0x0101u);
}

inline float2 SolveHorizPoly(float4 p12, float2 p3) {
    float2 a = p12.xy - p12.zw * 2.0 + p3;
    float2 b = p12.xy - p12.zw;
    bool linear = abs(a.y) < (1.0 / 65536.0);
    float ra = 1.0 / select(a.y, 1.0, linear);
    float rb = 0.5 / select(b.y, 1.0, b.y == 0.0);

    float d = sqrt(max(b.y * b.y - a.y * p12.y, 0.0));
    float t1 = (b.y - d) * ra;
    float t2 = (b.y + d) * ra;
    if (linear) {
        t1 = t2 = p12.y * rb;
    }
    return float2((a.x * t1 - b.x * 2.0) * t1 + p12.x,
                  (a.x * t2 - b.x * 2.0) * t2 + p12.x);
}

inline float2 SolveVertPoly(float4 p12, float2 p3) {
    float2 a = p12.xy - p12.zw * 2.0 + p3;
    float2 b = p12.xy - p12.zw;
    bool linear = abs(a.x) < (1.0 / 65536.0);
    float ra = 1.0 / select(a.x, 1.0, linear);
    float rb = 0.5 / select(b.x, 1.0, b.x == 0.0);

    float d = sqrt(max(b.x * b.x - a.x * p12.x, 0.0));
    float t1 = (b.x - d) * ra;
    float t2 = (b.x + d) * ra;
    if (linear) {
        t1 = t2 = p12.x * rb;
    }
    return float2((a.y * t1 - b.y * 2.0) * t1 + p12.y,
                  (a.y * t2 - b.y * 2.0) * t2 + p12.y);
}

inline uint2 CalcBandLoc(uint2 glyphLoc, uint offset) {
    uint2 bandLoc = uint2(glyphLoc.x + offset, glyphLoc.y);
    bandLoc.y += bandLoc.x >> kLogBandTextureWidth;
    bandLoc.x &= (1u << kLogBandTextureWidth) - 1u;
    return bandLoc;
}

inline float CalcCoverage(float xcov, float ycov, float xwgt, float ywgt, uint flags) {
    float coverage = max(
        abs(xcov * xwgt + ycov * ywgt) / max(xwgt + ywgt, 1.0 / 65536.0),
        min(abs(xcov), abs(ycov))
    );
    if ((flags & 0x1000u) == 0u) {
        coverage = saturate(coverage);
    } else {
        coverage = 1.0 - abs(1.0 - fract(coverage * 0.5) * 2.0);
    }
    return coverage;
}

fragment float4 slug_fs(
    SlugOut in [[stage_in]],
    constant CameraUniforms &cam [[buffer(0)]],
    texture2d<float, access::read> curveTex [[texture(0)]],
    texture2d<uint, access::read> bandTex [[texture(1)]]
) {
    float2 renderCoord = in.em;
    float2 pixelsPerEm = in.ppem;

    int2 bandMax = int2(int(in.glyphData.z), int(in.glyphData.w & 0x00FFu));
    float2 rawBand = renderCoord * in.banding.xy + in.banding.zw;
    float2 safeBand = select(rawBand, float2(0.0), !isfinite(rawBand));
    int2 bandIndex = int2(clamp(safeBand, float2(0.0), float2(bandMax)));
    uint2 glyphLoc = in.glyphData.xy;

    // Horizontal ray pass.
    float xcov = 0.0;
    float xwgt = 0.0;
    uint2 hbandData = bandTex.read(uint2(glyphLoc.x + uint(bandIndex.y), glyphLoc.y)).xy;
    uint2 hbandLoc = CalcBandLoc(glyphLoc, hbandData.y);

    for (uint ci = 0u; ci < hbandData.x; ci++) {
        uint2 curveLoc = bandTex.read(uint2(hbandLoc.x + ci, hbandLoc.y)).xy;
        float4 p12 = curveTex.read(curveLoc) - float4(renderCoord, renderCoord);
        float2 p3  = curveTex.read(uint2(curveLoc.x + 1u, curveLoc.y)).xy - renderCoord;

        if (max(max(p12.x, p12.z), p3.x) * pixelsPerEm.x < -0.5) break;

        uint code = CalcRootCode(p12.y, p12.w, p3.y);
        if (code != 0u) {
            float2 r = SolveHorizPoly(p12, p3) * pixelsPerEm.x;
            if ((code & 1u) != 0u) {
                xcov += saturate(r.x + 0.5);
                xwgt = max(xwgt, saturate(1.0 - abs(r.x) * 2.0));
            }
            if (code > 1u) {
                xcov -= saturate(r.y + 0.5);
                xwgt = max(xwgt, saturate(1.0 - abs(r.y) * 2.0));
            }
        }
    }

    // Fast single-axis pass for tiny micro-glyphs (< 7 drawable px/em) at mid-zoom:
    // halves GPU texture fetches & ALU while keeping crisp horizontal AA.
    float coverage;
    if (max(pixelsPerEm.x, pixelsPerEm.y) < 7.0) {
        if ((in.glyphData.w & 0x1000u) == 0u) {
            coverage = saturate(abs(xcov));
        } else {
            coverage = 1.0 - abs(1.0 - fract(abs(xcov) * 0.5) * 2.0);
        }
    } else {
        // Full dual-axis vertical ray pass for all readable sizes through 2500%+ macro zoom.
        float ycov = 0.0;
        float ywgt = 0.0;
        uint2 vbandData = bandTex.read(uint2(glyphLoc.x + uint(bandMax.y + 1) + uint(bandIndex.x), glyphLoc.y)).xy;
        uint2 vbandLoc = CalcBandLoc(glyphLoc, vbandData.y);

        for (uint ci = 0u; ci < vbandData.x; ci++) {
            uint2 curveLoc = bandTex.read(uint2(vbandLoc.x + ci, vbandLoc.y)).xy;
            float4 p12 = curveTex.read(curveLoc) - float4(renderCoord, renderCoord);
            float2 p3  = curveTex.read(uint2(curveLoc.x + 1u, curveLoc.y)).xy - renderCoord;

            if (max(max(p12.y, p12.w), p3.y) * pixelsPerEm.y < -0.5) break;

            uint code = CalcRootCode(p12.x, p12.z, p3.x);
            if (code != 0u) {
                float2 r = SolveVertPoly(p12, p3) * pixelsPerEm.y;
                if ((code & 1u) != 0u) {
                    ycov -= saturate(r.x + 0.5);
                    ywgt = max(ywgt, saturate(1.0 - abs(r.x) * 2.0));
                }
                if (code > 1u) {
                    ycov += saturate(r.y + 0.5);
                    ywgt = max(ywgt, saturate(1.0 - abs(r.y) * 2.0));
                }
            }
        }
        coverage = CalcCoverage(xcov, ycov, xwgt, ywgt, in.glyphData.w);
    }

    if (coverage <= 0.001) {
        discard_fragment();
    }
    coverage = pow(coverage, cam.gammaInv);
    float3 rgb = in.color.rgb;
    if (cam.recolorMode >= 1.5 && cam.einkGrain > 0.001) {
        float g = eink_paper_grain(in.localPt, cam.pxPerUnit);
        rgb *= (1.0 + g * cam.einkGrain * 0.016);
    }
    float a = in.color.a * coverage * cam.focusFade;
    return float4(rgb * a, a);
}

// ---------------------------------------------------------------------------
// Pass 2.5: Hybrid PDFium/OKLab Raster Figure Compositor
// ---------------------------------------------------------------------------

struct RasterUniforms {
    float4 pageRect; // (x, y, w, h) in page-local pts
    float4 uvRect;   // (u0, v0, u1, v1) normalized inside page texture
};

struct RasterOut {
    float4 position [[position]];
    float2 uv;
    float2 localPt;
};

vertex RasterOut raster_vs(
    uint vid [[vertex_id]],
    constant CameraUniforms &cam [[buffer(0)]],
    constant RasterUniforms &ru [[buffer(1)]]
) {
    float2 corner = float2((vid & 1) ? 1.0 : 0.0, (vid & 2) ? 1.0 : 0.0);
    float2 p = ru.pageRect.xy + ru.pageRect.zw * corner;
    RasterOut out;
    out.position = float4((p + cam.pageOffset) * cam.zoomScale, 0.0, 1.0);
    out.uv = mix(ru.uvRect.xy, ru.uvRect.zw, corner);
    out.localPt = p;
    return out;
}

fragment float4 raster_fs(
    RasterOut in [[stage_in]],
    constant CameraUniforms &cam [[buffer(0)]],
    texture2d<float, access::sample> pageTex [[texture(0)]]
) {
    constexpr sampler s(filter::linear, mip_filter::linear, address::clamp_to_edge);
    float4 tex = pageTex.sample(s, in.uv);
    float3 rgb = tex.rgb;
    bool isEInk = (cam.recolorMode >= 1.5);
    bool isDark = (!isEInk && cam.recolorMode > 0.5);
    if (isEInk) {
        float3 lab = linear_to_oklab(rgb);
        float L = clamp(lab.x, 0.0, 1.0);
        // Optional 16-level Carta 1300 quasi-blue-noise dithering ONLY on smooth shaded/photographic midtones
        // (fwidth(L) gradient guard protects antialiased text edges and crisp line art on mixed PDFium pages).
        if (cam.einkParams.y > 0.5) {
            float gradL = fwidth(L);
            float edgeGuard = 1.0 - smoothstep(0.04, 0.14, gradL);
            float photoMask = smoothstep(0.05, 0.14, L) * (1.0 - smoothstep(0.90, 0.97, L)) * edgeGuard;
            if (photoMask > 0.001) {
                float noise = eink_ign_noise(in.position.xy) - 0.5;
                float Lq = floor(L * 15.0 + 0.5 + noise * 0.85) / 15.0;
                L = mix(L, clamp(Lq, 0.0, 1.0), photoMask);
            }
        }
        float contrastExp = max(cam.einkParams.w, 0.5);
        float blackFloor = cam.einkTintScale.w;
        if (cam.recolorMode < 2.5) {
            float Lc = pow(L, contrastExp);
            float y = Lc * Lc * Lc;
            rgb = cam.einkTintScale.rgb * mix(blackFloor, 1.0, y);
        } else {
            float chromaScale = cam.einkParams.x;
            float c = length(lab.yz);
            float cfaDarken = 1.0 - min(c * 0.45, 0.14);
            float Lc = pow(clamp(L * cfaDarken, 0.0, 1.0), contrastExp);
            float3 mapped = oklab_to_linear(float3(Lc, lab.y * chromaScale, lab.z * chromaScale));
            rgb = cam.einkTintScale.rgb * mix(float3(blackFloor), float3(1.0), mapped);
        }
        if (cam.einkGrain > 0.001) {
            float g = eink_paper_grain(in.localPt, cam.pxPerUnit);
            rgb *= (1.0 + g * cam.einkGrain * 0.028);
        }
    } else if (isDark) {
        // Gentle OKLab darkening for white-background plots while preserving figure hues.
        float3 lab = linear_to_oklab(rgb);
        float chroma = length(lab.yz);
        // Only invert near-white diagram backgrounds; keep photos natural.
        if (chroma < 0.04 && lab.x > 0.85) {
            rgb = oklab_to_linear(float3(0.215, lab.y, lab.z));
        } else {
            float L_new = mix(0.86, 0.215, smoothstep(0.0, 1.0, lab.x));
            rgb = mix(rgb, oklab_to_linear(float3(L_new, lab.y, lab.z)), (chroma < 0.08) ? 0.85 : 0.35);
        }
    }
    if (cam.focusFade < 0.999) {
        float3 deskCol = isEInk
            ? (cam.paperColor.rgb * cam.einkParams.z)
            : (isDark ? float3(0.011, 0.011, 0.012) : float3(0.825, 0.818, 0.785));
        float3 dimmedPaper = mix(cam.paperColor.rgb, deskCol, (1.0 - cam.focusFade) * 0.42);
        rgb = mix(dimmedPaper, rgb, cam.focusFade);
    }
    return float4(rgb * tex.a, tex.a);
}

// ---------------------------------------------------------------------------
// Pass 4: GPU Highlights, Solid/Dotted Underlines & Live Text Selection (1 Draw Call!)
// ---------------------------------------------------------------------------

struct AnnotQuadGPU {
    float4 relRect; // (x, y, w, h) relative to camera center in world pts
    float4 color;   // (r, g, b, alpha) linear RGB
    uint style;     // 0 = highlight, 1 = solid underline, 2 = dotted underline, 3 = live selection
    uint flags;     // bit 0 = has note dot, bit 1 = inspected outline
    uint pad0;
    uint pad1;
};

struct AnnotOut {
    float4 position [[position]];
    float2 localPt;
    float2 quadSize [[flat]];
    float4 color    [[flat]];
    uint style      [[flat]];
    uint flags      [[flat]];
};

vertex AnnotOut annot_vs(
    uint vid [[vertex_id]],
    uint iid [[instance_id]],
    constant CameraUniforms &cam [[buffer(0)]],
    device const AnnotQuadGPU *quads [[buffer(1)]]
) {
    AnnotQuadGPU q = quads[iid];
    float2 uv = float2((vid & 1) ? 1.0 : 0.0, (vid & 2) ? 1.0 : 0.0);
    float2 localPt = q.relRect.zw * uv;
    float2 p = q.relRect.xy + localPt;

    AnnotOut out;
    out.position = float4(p * cam.zoomScale, 0.0, 1.0);
    out.localPt = localPt;
    out.quadSize = q.relRect.zw;
    out.color = q.color;
    out.style = q.style;
    out.flags = q.flags;
    return out;
}

fragment float4 annot_fs(
    AnnotOut in [[stage_in]],
    constant CameraUniforms &cam [[buffer(0)]]
) {
    float2 pxPos = in.localPt * cam.pxPerUnit;
    float2 pxSize = max(in.quadSize * cam.pxPerUnit, float2(1.0));
    // Convert sRGB highlight/underline color into linear light for the .bgra8Unorm_srgb framebuffer.
    float3 rgb = pow(max(in.color.rgb, float3(0.0)), float3(2.2));
    float a = 0.0;

    if (in.style == 1u || in.style == 2u) {
        // Solid (1) or dotted/dashed (2, agent layer) underline anchored to bottom of rect.
        float linePx = clamp(pxSize.y * 0.20, 2.4, 4.6);
        float distFromBottom = pxSize.y - pxPos.y;
        float yMask = 1.0 - smoothstep(linePx - 0.6, linePx + 0.4, distFromBottom);
        if (yMask <= 0.005) {
            // Optional inspected outline around underline box.
            if ((in.flags & 2u) != 0u) {
                float edge = min(min(pxPos.x, pxSize.x - pxPos.x), min(pxPos.y, pxSize.y - pxPos.y));
                if (edge < 1.5) {
                    float oa = 0.65;
                    float3 outRgb = (cam.recolorMode >= 1.5)
                        ? ((cam.recolorMode < 2.5) ? (cam.einkTintScale.rgb * 0.22) : (cam.einkTintScale.rgb * rgb))
                        : rgb;
                    return float4(outRgb * oa, oa);
                }
            }
            discard_fragment();
        }
        float xMask = 1.0;
        if (in.style == 2u) {
            float period = max(7.5, linePx * 3.0);
            float phase = fract(pxPos.x / period);
            xMask = 1.0 - smoothstep(0.54, 0.66, phase);
        }
        a = in.color.a * yMask * xMask;
    } else {
        // Translucent rounded highlight (0) or live selection (3).
        float radius = (in.style == 3u) ? 2.0 : clamp(pxSize.y * 0.18, 2.0, 4.5);
        float2 halfSz = pxSize * 0.5;
        float2 d = abs(pxPos - halfSz) - max(halfSz - float2(radius), float2(0.0));
        float sdf = length(max(d, 0.0)) + min(max(d.x, d.y), 0.0) - radius;
        float mask = 1.0 - smoothstep(-0.5, 0.6, sdf);
        a = in.color.a * mask;

        // Crisp focus border when this annotation is currently being inspected.
        if ((in.flags & 2u) != 0u && sdf <= 0.6 && sdf >= -1.8) {
            a = max(a, 0.85 * mask);
        }
    }

    // Tiny solid note indicator dot on top-right corner when a highlight carries a note.
    if ((in.flags & 1u) != 0u) {
        float dotR = clamp(pxSize.y * 0.16, 2.2, 4.2);
        float2 dotCenter = float2(max(dotR + 1.0, pxSize.x - dotR - 1.0), dotR + 1.0);
        float dd = length(pxPos - dotCenter);
        float dotMask = 1.0 - smoothstep(dotR - 0.6, dotR + 0.5, dd);
        if (dotMask > 0.01) {
            a = max(a, 0.94 * dotMask);
        }
    }

    if (a <= 0.002) {
        discard_fragment();
    }
    if (cam.recolorMode >= 1.5) {
        if (cam.recolorMode < 2.5) {
            // Carta 1300 monochrome: archival stone wash for highlights, crisp graphite for underlines/selection.
            float3 pigment = (in.style == 1u || in.style == 2u)
                ? (cam.einkTintScale.rgb * 0.22)
                : ((in.style == 3u) ? (cam.einkTintScale.rgb * 0.56) : (cam.einkTintScale.rgb * 0.68));
            float aScaled = (in.style == 0u) ? (a * 0.68) : a;
            return float4(pigment * aScaled, aScaled);
        } else {
            // Kaleido Color: muted physical highlighter pigment scaled to virtual paper luminance.
            float3 lab = linear_to_oklab(rgb);
            float cScale = max(cam.einkParams.x * 1.25, 0.34);
            float L = clamp(lab.x * 0.90, 0.20, 0.88);
            float3 muted = oklab_to_linear(float3(L, lab.y * cScale, lab.z * cScale));
            float3 lifted = mix(float3(cam.einkTintScale.w), float3(1.0), muted);
            float3 pigment = cam.einkTintScale.rgb * lifted;
            return float4(pigment * a, a);
        }
    }
    return float4(rgb * a, a);
}
"""#
}
