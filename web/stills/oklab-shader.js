/**
 * hoja.crafter.run — Live WebGL2 OKLab Ink Transfer Shader
 * Exact GLSL port of src/recolor.rs
 * (Björn Ottosson OKLab matrices, neutral lightness transfer, smoothstep chroma gate,
 *  8-step binary gamut clamp, and raster photo rectangle masking).
 */

const VERTEX_SHADER = `#version 300 es
precision highp float;

const vec2 POS[4] = vec2[4](
  vec2(-1.0, -1.0),
  vec2( 1.0, -1.0),
  vec2(-1.0,  1.0),
  vec2( 1.0,  1.0)
);

out vec2 vUv;

void main() {
  vec2 p = POS[gl_VertexID];
  // Top-down UV (0,0 = top-left of document, 1,1 = bottom-right)
  vUv = vec2(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
  gl_Position = vec4(p, 0.0, 1.0);
}
`;

const FRAGMENT_SHADER = `#version 300 es
precision highp float;

in vec2 vUv;
out vec4 fragColor;

uniform sampler2D uTex;
uniform vec2 uResolution;
uniform vec2 uTexSize;

// Theme endpoints in sRGB [0..1] (defaults: #18181b bg, #f4f4f5 fg)
uniform vec3 uBgSrgb;
uniform vec3 uFgSrgb;
uniform float uPaperL;
uniform float uInkL;

// Optical wipe progress:
// - uWipeMode = 1.0 -> split wipe at x = uWipePos (paper left, OKLab dark glass right)
// - uWipeMode = 0.0 -> uniform blend factor uWipePos across full sheet
uniform float uWipePos;
uniform float uWipeMode;
uniform float uWipeGlow;

// UV viewport window into the paper texture: (x0, y0, x1, y1) in top-down UV
uniform vec4 uUvWindow;

// Raster photo mask rectangle in document top-down UV: (x0, y0, x1, y1)
// Matches recolor_page_rgba active_masks (area < 75%)
uniform vec4 uPhotoRect;

// Optional rubber-band selection focus rect in document UV (x0, y0, x1, y1)
// When uDimOutside > 0, dims pixels outside the selection rect slightly
uniform vec4 uSelectRect;
uniform float uDimOutside;

// Optional live-compile scan sheen (Chapter 4 subtle polish)
uniform float uShowBeam;

// --- Exact sRGB <-> Linear <-> OKLab port from src/recolor.rs ---

float srgbToLinearCh(float x) {
  return (x <= 0.04045) ? (x / 12.92) : pow((x + 0.055) / 1.055, 2.4);
}

vec3 srgbToLinear(vec3 c) {
  return vec3(srgbToLinearCh(c.r), srgbToLinearCh(c.g), srgbToLinearCh(c.b));
}

float linearToSrgbCh(float x) {
  float c = clamp(x, 0.0, 1.0);
  return (c <= 0.0031308) ? (12.92 * c) : (1.055 * pow(c, 1.0 / 2.4) - 0.055);
}

vec3 linearToSrgb(vec3 c) {
  return vec3(linearToSrgbCh(c.r), linearToSrgbCh(c.g), linearToSrgbCh(c.b));
}

float cbrtSigned(float x) {
  return sign(x) * pow(abs(x), 1.0 / 3.0);
}

vec3 rgbToOklab(vec3 srgb) {
  vec3 lin = srgbToLinear(srgb);
  float l = 0.4122214708 * lin.r + 0.5363325363 * lin.g + 0.0514459929 * lin.b;
  float m = 0.2119034982 * lin.r + 0.6806995451 * lin.g + 0.1073969566 * lin.b;
  float s = 0.0883024619 * lin.r + 0.2817188376 * lin.g + 0.6299787005 * lin.b;

  float l_ = cbrtSigned(l);
  float m_ = cbrtSigned(m);
  float s_ = cbrtSigned(s);

  return vec3(
    0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_,
    1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_,
    0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_
  );
}

vec3 oklabToLinearRgb(vec3 c) {
  float l_ = c.x + 0.3963377774 * c.y + 0.2158037573 * c.z;
  float m_ = c.x - 0.1055613458 * c.y - 0.0638541728 * c.z;
  float s_ = c.x - 0.0894841775 * c.y - 1.2914855480 * c.z;

  float l = l_ * l_ * l_;
  float m = m_ * m_ * m_;
  float s = s_ * s_ * s_;

  return vec3(
     4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s
  );
}

bool inGamut(vec3 rgb) {
  return rgb.r >= -0.001 && rgb.r <= 1.001
      && rgb.g >= -0.001 && rgb.g <= 1.001
      && rgb.b >= -0.001 && rgb.b <= 1.001;
}

vec3 oklabToRgbClamped(vec3 c) {
  vec3 lin = oklabToLinearRgb(c);
  if (inGamut(lin)) {
    return linearToSrgb(lin);
  }
  float lo = 0.0;
  float hi = 1.0;
  for (int i = 0; i < 8; i++) {
    float mid = 0.5 * (lo + hi);
    vec3 probe = vec3(c.x, c.y * mid, c.z * mid);
    if (inGamut(oklabToLinearRgb(probe))) {
      lo = mid;
    } else {
      hi = mid;
    }
  }
  return linearToSrgb(oklabToLinearRgb(vec3(c.x, c.y * lo, c.z * lo)));
}

vec3 recolorOklab(vec3 srgb, vec3 bgLab, vec3 fgLab) {
  vec3 lab = rgbToOklab(srgb);
  float denom = max(uPaperL - uInkL, 0.05);
  float tRaw = clamp((uPaperL - lab.x) / denom, 0.0, 1.0);
  // Compensate anti-aliased serif stroke thinning when mipmap-downsampled on dark glass
  // while keeping pure paper (t=0) and full ink (t=1) exact.
  float t = pow(tRaw, 0.72);
  vec3 neutral = mix(bgLab, fgLab, t);
  float chroma = length(lab.yz);
  float w = smoothstep(0.03, 0.08, chroma);
  // Boost chromatic readability slightly on dark backgrounds while preserving exact hue angle
  float darkChromaL = mix(neutral.x, max(neutral.x, 0.62), w * 0.55);
  vec3 outLab = vec3(darkChromaL, mix(neutral.yz, lab.yz * (1.0 + 0.12 * w), w));
  return oklabToRgbClamped(outLab);
}

// Fast anti-banding film dither & subtle cotton paper grain
float hash12(vec2 p) {
  vec3 p3 = fract(vec3(p.xyx) * 0.1031);
  p3 += dot(p3, p3.yzx + 33.33);
  return fract((p3.x + p3.y) * p3.z);
}

void main() {
  // Map screen UV through crop/zoom window into document top-down UV
  vec2 docUv = mix(uUvWindow.xy, uUvWindow.zw, vUv);

  // Sample crisp document pixel (with soft white-paper clamp outside bounds)
  vec3 srcSrgb = texture(uTex, clamp(docUv, vec2(0.0), vec2(1.0))).rgb;
  if (docUv.x < 0.0 || docUv.x > 1.0 || docUv.y < 0.0 || docUv.y > 1.0) {
    srcSrgb = vec3(1.0);
  }

  // Slight warm archival cotton tint on pure paper (physical desk lamp warmth)
  vec3 cottonPaper = srcSrgb * vec3(0.985, 0.976, 0.955);

  // Subtle top-left drafting lamp illumination gradient on paper side
  float lamp = 1.0 + 0.028 * (1.0 - length((vUv - vec2(0.22, 0.18)) * vec2(1.0, 1.2)));
  vec3 litPaper = clamp(cottonPaper * lamp, 0.0, 1.0);

  // Photo mask test (matches recolor_page_rgba in src/recolor.rs)
  bool inPhoto = (uPhotoRect.z > uPhotoRect.x)
    && docUv.x >= uPhotoRect.x && docUv.x <= uPhotoRect.z
    && docUv.y >= uPhotoRect.y && docUv.y <= uPhotoRect.w;

  vec3 bgLab = rgbToOklab(uBgSrgb);
  vec3 fgLab = rgbToOklab(uFgSrgb);
  vec3 recolored = inPhoto ? srcSrgb : recolorOklab(srcSrgb, bgLab, fgLab);

  // Subtle terminal glass ambient sheen (top-left grazing reflection, very restrained)
  float glassSheen = 0.016 * smoothstep(0.95, 0.0, length((vUv - vec2(0.18, 0.12)) * vec2(1.1, 1.4)));
  vec3 litGlass = clamp(recolored + vec3(glassSheen * (inPhoto ? 0.25 : 1.0)), 0.0, 1.0);

  // Wipe mix: 0 = cotton paper, 1 = OKLab terminal glass
  float darkMask;
  float distToBeam = 10.0;
  if (uWipeMode > 0.5) {
    // Crisp 1.5px optical boundary at vUv.x == uWipePos
    float pxWidth = 1.4 / max(uResolution.x, 1.0);
    darkMask = smoothstep(uWipePos - pxWidth, uWipePos + pxWidth, vUv.x);
    distToBeam = abs(vUv.x - uWipePos) * uResolution.x;
  } else {
    darkMask = clamp(uWipePos, 0.0, 1.0);
  }

  vec3 color = mix(litPaper, litGlass, darkMask);

  // Surgical 1px Hoja sigma orange (#f97316) optical calibration hairline (zero muddy spill!)
  if (uShowBeam > 0.5 && uWipeMode > 0.5) {
    vec3 sigmaOrange = vec3(0.976, 0.451, 0.086);
    float coreLine = exp(-pow(distToBeam / 0.72, 2.0));
    // Ultra-tight 4.5px micro optical edge on dark glass side only, leaving adjacent text crystal clear
    float sideMask = smoothstep(-0.8, 0.8, (vUv.x - uWipePos) * uResolution.x);
    float tightEdge = exp(-distToBeam / 4.5) * 0.22 * sideMask * uWipeGlow;
    color = mix(color, sigmaOrange, clamp(coreLine * 0.96, 0.0, 1.0));
    color += sigmaOrange * tightEdge;
  }

  // Optional Chapter 3 selection dimming outside Equation (1)
  if (uDimOutside > 0.001 && uSelectRect.z > uSelectRect.x) {
    bool inSel = docUv.x >= uSelectRect.x && docUv.x <= uSelectRect.z
              && docUv.y >= uSelectRect.y && docUv.y <= uSelectRect.w;
    if (!inSel) {
      color *= (1.0 - uDimOutside * 0.44);
    }
  }

  // Subtle cotton paper tooth on light half + anti-banding dither on dark half
  float n = hash12(gl_FragCoord.xy) - 0.5;
  float grainAmp = mix(0.011, 0.006, darkMask);
  color = clamp(color + vec3(n * grainAmp), 0.0, 1.0);

  fragColor = vec4(color, 1.0);
}
`;

function compileShader(gl, type, source) {
  const sh = gl.createShader(type);
  gl.shaderSource(sh, source);
  gl.compileShader(sh);
  if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
    const log = gl.getShaderInfoLog(sh);
    gl.deleteShader(sh);
    throw new Error(`Shader compile error: ${log}`);
  }
  return sh;
}

export class OklabPaperRenderer {
  constructor(canvas, options = {}) {
    this.canvas = canvas;
    const gl = canvas.getContext("webgl2", {
      antialias: true,
      alpha: false,
      premultipliedAlpha: false,
      preserveDrawingBuffer: true,
    });
    if (!gl) {
      throw new Error("WebGL2 unavailable");
    }
    this.gl = gl;

    const vs = compileShader(gl, gl.VERTEX_SHADER, VERTEX_SHADER);
    const fs = compileShader(gl, gl.FRAGMENT_SHADER, FRAGMENT_SHADER);
    const program = gl.createProgram();
    gl.attachShader(program, vs);
    gl.attachShader(program, fs);
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      throw new Error(`Program link error: ${gl.getProgramInfoLog(program)}`);
    }
    this.program = program;
    this.vao = gl.createVertexArray();

    this.uniforms = {
      uTex: gl.getUniformLocation(program, "uTex"),
      uResolution: gl.getUniformLocation(program, "uResolution"),
      uTexSize: gl.getUniformLocation(program, "uTexSize"),
      uBgSrgb: gl.getUniformLocation(program, "uBgSrgb"),
      uFgSrgb: gl.getUniformLocation(program, "uFgSrgb"),
      uPaperL: gl.getUniformLocation(program, "uPaperL"),
      uInkL: gl.getUniformLocation(program, "uInkL"),
      uWipePos: gl.getUniformLocation(program, "uWipePos"),
      uWipeMode: gl.getUniformLocation(program, "uWipeMode"),
      uWipeGlow: gl.getUniformLocation(program, "uWipeGlow"),
      uUvWindow: gl.getUniformLocation(program, "uUvWindow"),
      uPhotoRect: gl.getUniformLocation(program, "uPhotoRect"),
      uSelectRect: gl.getUniformLocation(program, "uSelectRect"),
      uDimOutside: gl.getUniformLocation(program, "uDimOutside"),
      uShowBeam: gl.getUniformLocation(program, "uShowBeam"),
    };

    this.tex = gl.createTexture();
    this.texWidth = 1;
    this.texHeight = 1;

    this.state = {
      bgSrgb: options.bgSrgb || [0x16 / 255, 0x16 / 255, 0x19 / 255],
      fgSrgb: options.fgSrgb || [0xf7 / 255, 0xf7 / 255, 0xf8 / 255],
      paperL: options.paperL ?? 0.99,
      inkL: options.inkL ?? 0.14,
      wipePos: options.wipePos ?? 0.5,
      wipeMode: options.wipeMode ?? 1.0,
      wipeGlow: options.wipeGlow ?? 1.0,
      uvWindow: options.uvWindow || [0.0, 0.0, 1.0, 1.0],
      photoRect: options.photoRect || [0.0, 0.0, 0.0, 0.0],
      selectRect: options.selectRect || [0.0, 0.0, 0.0, 0.0],
      dimOutside: options.dimOutside ?? 0.0,
      showBeam: options.showBeam ?? 1.0,
    };
  }

  async loadTexture(url) {
    const img = new Image();
    img.decoding = "async";
    img.src = url;
    await img.decode();
    const gl = this.gl;
    gl.bindTexture(gl.TEXTURE_2D, this.tex);
    gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, img);
    gl.generateMipmap(gl.TEXTURE_2D);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);

    const aniso = gl.getExtension("EXT_texture_filter_anisotropic");
    if (aniso) {
      const max = gl.getParameter(aniso.MAX_TEXTURE_MAX_ANISOTROPY_EXT);
      gl.texParameterf(gl.TEXTURE_2D, aniso.TEXTURE_MAX_ANISOTROPY_EXT, Math.min(8, max));
    }

    this.texWidth = img.naturalWidth;
    this.texHeight = img.naturalHeight;
    this.render();
  }

  setState(patch) {
    Object.assign(this.state, patch);
    this.render();
  }

  resize() {
    const rect = this.canvas.getBoundingClientRect();
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = Math.max(1, Math.round(rect.width * dpr));
    const h = Math.max(1, Math.round(rect.height * dpr));
    if (this.canvas.width !== w || this.canvas.height !== h) {
      this.canvas.width = w;
      this.canvas.height = h;
    }
    this.render();
  }

  render() {
    const gl = this.gl;
    const w = this.canvas.width;
    const h = this.canvas.height;
    if (w <= 1 || h <= 1) return;

    gl.viewport(0, 0, w, h);
    gl.useProgram(this.program);
    gl.bindVertexArray(this.vao);

    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.tex);
    gl.uniform1i(this.uniforms.uTex, 0);

    gl.uniform2f(this.uniforms.uResolution, w, h);
    gl.uniform2f(this.uniforms.uTexSize, this.texWidth, this.texHeight);
    gl.uniform3fv(this.uniforms.uBgSrgb, this.state.bgSrgb);
    gl.uniform3fv(this.uniforms.uFgSrgb, this.state.fgSrgb);
    gl.uniform1f(this.uniforms.uPaperL, this.state.paperL);
    gl.uniform1f(this.uniforms.uInkL, this.state.inkL);
    gl.uniform1f(this.uniforms.uWipePos, this.state.wipePos);
    gl.uniform1f(this.uniforms.uWipeMode, this.state.wipeMode);
    gl.uniform1f(this.uniforms.uWipeGlow, this.state.wipeGlow);
    gl.uniform4fv(this.uniforms.uUvWindow, this.state.uvWindow);
    gl.uniform4fv(this.uniforms.uPhotoRect, this.state.photoRect);
    gl.uniform4fv(this.uniforms.uSelectRect, this.state.selectRect);
    gl.uniform1f(this.uniforms.uDimOutside, this.state.dimOutside);
    gl.uniform1f(this.uniforms.uShowBeam, this.state.showBeam);

    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
  }
}

// Measured normalized document coordinates from paper-sheet.png (2040x2640)
export const PAPER_METRICS = {
  aspect: 2040 / 2640, // US Letter 0.7727
  fullWindow: [0.0, 0.0, 1.0, 1.0],
  // Odd/even auto-crop window (strips left arXiv stamp + wide NeurIPS margins)
  cropWindow: [0.118, 0.032, 0.892, 0.948],
  // Zoomed Equation (1) window for Chapters 2 & 3 (centered on Section 1 + Eq 1 + top of Fig 1)
  zoomEqWindow: [0.118, 0.242, 0.892, 0.705],
  // Exact Figure 2 optical dispersion raster rectangle (masked from OKLab transfer)
  photoRect: [0.5353, 0.7364, 0.8667, 0.8439],
  // Exact Equation (1) rubber-band selection rect in document UV
  eqSelectRect: [0.285, 0.342, 0.888, 0.415],
};
