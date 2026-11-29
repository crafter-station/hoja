/**
 * hoja.crafter.run — Faithful WebGL2 OKLab Ink Transfer Engine
 *
 * Implements the exact perceptual transfer from src/recolor.rs (lines 40-278):
 * - sRGB <-> linear <-> OKLab (Björn Ottosson matrices)
 * - Neutral lightness transfer t = clamp((paper_l - lab.l) / max(paper_l - ink_l, 0.05), 0, 1)
 * - Chroma gate w = smoothstep(0.03, 0.08, hypot(a, b)) with zero artificial hue/chroma boosts
 * - 8-step binary sRGB gamut clamp
 * - Raster photo mask skipping recolor ONLY when rect area < 75% of page area (with zero sheen/grain on masked pixels)
 * - Dual pre-uploaded textures (paper-sheet.png + sample-math.png) for zero-cut Ch 4 live compile transition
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
  vUv = vec2(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
  gl_Position = vec4(p, 0.0, 1.0);
}
`;

const FRAGMENT_SHADER = `#version 300 es
precision highp float;

in vec2 vUv;
out vec4 fragColor;

uniform sampler2D uTexPaper;
uniform sampler2D uTexNote;
uniform vec2 uResolution;

// Exact OSC 11/10 theme endpoints in sRGB [0..1] (#18181b bg, #f4f4f5 fg)
uniform vec3 uBgSrgb;
uniform vec3 uFgSrgb;
uniform float uPaperL;
uniform float uInkL;

// Ch 1 optical wipe boundary in viewport X [0..1]:
// left of uWipePos = original paper, right of uWipePos = exact src/recolor.rs OKLab transfer
uniform float uWipePos;
uniform float uBeamOpacity;

// Viewport UV windows for paper-sheet.png and sample-math.png
uniform vec4 uPaperWindow;
uniform vec4 uNoteWindow;

// Embedded raster photo mask rectangle in document UV (x0, y0, x1, y1)
uniform vec4 uPhotoRect;

// Ch 3 selection focus rect in document UV (x0, y0, x1, y1)
uniform vec4 uSelectRect;
uniform float uDimOutside;

// Ch 4 live compile wipe [0..1] transitioning smoothly from arXiv sheet -> sample-math.md
uniform float uCompileT;

// --- Exact line-for-line port of src/recolor.rs ---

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

vec3 recolorOklabExact(vec3 srgb, vec3 bgLab, vec3 fgLab) {
  vec3 lab = rgbToOklab(srgb);
  float denom = max(uPaperL - uInkL, 0.05);
  float t = clamp((uPaperL - lab.x) / denom, 0.0, 1.0);
  vec3 neutral = mix(bgLab, fgLab, t);
  float chroma = length(lab.yz);
  float w = smoothstep(0.03, 0.08, chroma);
  vec3 outLab = vec3(neutral.x, mix(neutral.yz, lab.yz, w));
  return oklabToRgbClamped(outLab);
}

void main() {
  vec3 bgLab = rgbToOklab(uBgSrgb);
  vec3 fgLab = rgbToOklab(uFgSrgb);

  // 1. Sample primary paper specimen (with crisp white paper clamp outside doc bounds)
  vec2 paperUv = mix(uPaperWindow.xy, uPaperWindow.zw, vUv);
  vec3 paperSrc = vec3(1.0);
  if (paperUv.x >= 0.0 && paperUv.x <= 1.0 && paperUv.y >= 0.0 && paperUv.y <= 1.0) {
    paperSrc = texture(uTexPaper, paperUv).rgb;
  }

  // Exact < 75% page-area mask test matching src/recolor.rs:258
  float photoW = max(0.0, uPhotoRect.z - uPhotoRect.x);
  float photoH = max(0.0, uPhotoRect.w - uPhotoRect.y);
  float photoArea = photoW * photoH;
  bool inPhoto = (photoArea > 0.0 && photoArea < 0.75)
    && paperUv.x >= uPhotoRect.x && paperUv.x <= uPhotoRect.z
    && paperUv.y >= uPhotoRect.y && paperUv.y <= uPhotoRect.w;

  vec3 paperRecolored = inPhoto ? paperSrc : recolorOklabExact(paperSrc, bgLab, fgLab);

  // Ch 1 optical wipe boundary (left = untouched paper, right = exact OKLab dark glass)
  float pxW = 1.2 / max(uResolution.x, 1.0);
  float darkMask = smoothstep(uWipePos - pxW, uWipePos + pxW, vUv.x);
  vec3 sheetColor = mix(paperSrc, paperRecolored, darkMask);

  // Surgical 1px Hoja sigma orange (#f97316) optical calibration line during Ch 1 wipe
  if (uBeamOpacity > 0.001) {
    float distPx = abs(vUv.x - uWipePos) * uResolution.x;
    vec3 sigmaOrange = vec3(0.976, 0.451, 0.086);
    float coreLine = exp(-pow(distPx / 0.72, 2.0));
    float sideMask = smoothstep(-0.8, 0.8, (vUv.x - uWipePos) * uResolution.x);
    float edgeScatter = exp(-distPx / 4.0) * 0.18 * sideMask;
    sheetColor = mix(sheetColor, sigmaOrange, clamp(coreLine * 0.96 * uBeamOpacity, 0.0, 1.0));
    sheetColor += sigmaOrange * edgeScatter * uBeamOpacity;
  }

  // Ch 3 selection dimming outside Equation (1)
  if (uDimOutside > 0.001 && uSelectRect.z > uSelectRect.x) {
    bool inSel = paperUv.x >= uSelectRect.x && paperUv.x <= uSelectRect.z
              && paperUv.y >= uSelectRect.y && paperUv.y <= uSelectRect.w;
    if (!inSel) {
      sheetColor *= (1.0 - uDimOutside * 0.42);
    }
  }

  // 2. Ch 4 live compile transition: paper sheet -> sample-math.md (both in exact OKLab ink)
  if (uCompileT > 0.001) {
    vec2 noteUv = mix(uNoteWindow.xy, uNoteWindow.zw, vUv);
    vec3 noteSrc = vec3(1.0);
    if (noteUv.x >= 0.0 && noteUv.x <= 1.0 && noteUv.y >= 0.0 && noteUv.y <= 1.0) {
      noteSrc = texture(uTexNote, noteUv).rgb;
    }
    vec3 noteRecolored = recolorOklabExact(noteSrc, bgLab, fgLab);

    // Top-to-bottom 98ms typst compile scanline reveal
    float pxH = 2.0 / max(uResolution.y, 1.0);
    float compileMask = 1.0 - smoothstep(uCompileT - pxH, uCompileT + pxH, vUv.y);
    sheetColor = mix(sheetColor, noteRecolored, compileMask);

    // Subtle green/orange live-watch scanline only while sweeping (fades out at 0 and 1)
    float sweepActive = smoothstep(0.0, 0.08, uCompileT) * (1.0 - smoothstep(0.92, 1.0, uCompileT));
    float distY = abs(vUv.y - uCompileT) * uResolution.y;
    float scanLine = exp(-pow(distY / 1.1, 2.0)) * sweepActive;
    sheetColor = mix(sheetColor, vec3(0.525, 0.937, 0.675), clamp(scanLine * 0.85, 0.0, 1.0));
  }

  fragColor = vec4(sheetColor, 1.0);
}
`;

export const PAPER_METRICS = {
  aspect: 2040 / 2640,
  noteAspect: 1467 / 935,
  fullWindow: [0.0, 0.0, 1.0, 1.0] as [number, number, number, number],
  cropWindow: [0.118, 0.032, 0.892, 0.948] as [number, number, number, number],
  photoRect: [0.5353, 0.7364, 0.8667, 0.8439] as [
    number,
    number,
    number,
    number,
  ],
  eqSelectRect: [0.285, 0.342, 0.888, 0.415] as [
    number,
    number,
    number,
    number,
  ],
};

export interface OklabUniformState {
  bgSrgb: [number, number, number];
  fgSrgb: [number, number, number];
  paperL: number;
  inkL: number;
  wipePos: number;
  beamOpacity: number;
  paperWindow: [number, number, number, number];
  noteWindow: [number, number, number, number];
  photoRect: [number, number, number, number];
  selectRect: [number, number, number, number];
  dimOutside: number;
  compileT: number;
}

function compileShader(
  gl: WebGL2RenderingContext,
  type: number,
  source: string,
): WebGLShader {
  const sh = gl.createShader(type);
  if (!sh) throw new Error("Failed to create WebGL2 shader");
  gl.shaderSource(sh, source);
  gl.compileShader(sh);
  if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
    const log = gl.getShaderInfoLog(sh) || "Unknown shader error";
    gl.deleteShader(sh);
    throw new Error(log);
  }
  return sh;
}

export class OklabDualRenderer {
  private canvas: HTMLCanvasElement;
  private gl: WebGL2RenderingContext;
  private program: WebGLProgram;
  private vao: WebGLVertexArrayObject;
  private texPaper: WebGLTexture;
  private texNote: WebGLTexture;
  private uniforms: Record<string, WebGLUniformLocation | null>;
  public ready = false;
  public state: OklabUniformState;

  constructor(canvas: HTMLCanvasElement) {
    this.canvas = canvas;
    const gl = canvas.getContext("webgl2", {
      antialias: true,
      alpha: false,
      premultipliedAlpha: false,
      preserveDrawingBuffer: false,
      powerPreference: "high-performance",
    });
    if (!gl) throw new Error("WebGL2 unavailable");
    this.gl = gl;

    const vs = compileShader(gl, gl.VERTEX_SHADER, VERTEX_SHADER);
    const fs = compileShader(gl, gl.FRAGMENT_SHADER, FRAGMENT_SHADER);
    const program = gl.createProgram();
    if (!program) throw new Error("Failed to create WebGL2 program");
    gl.attachShader(program, vs);
    gl.attachShader(program, fs);
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      throw new Error(gl.getProgramInfoLog(program) || "Program link error");
    }
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    this.program = program;

    const vao = gl.createVertexArray();
    if (!vao) throw new Error("Failed to create VAO");
    this.vao = vao;

    const texPaper = gl.createTexture();
    const texNote = gl.createTexture();
    if (!texPaper || !texNote) throw new Error("Failed to create textures");
    this.texPaper = texPaper;
    this.texNote = texNote;

    this.uniforms = {
      uTexPaper: gl.getUniformLocation(program, "uTexPaper"),
      uTexNote: gl.getUniformLocation(program, "uTexNote"),
      uResolution: gl.getUniformLocation(program, "uResolution"),
      uBgSrgb: gl.getUniformLocation(program, "uBgSrgb"),
      uFgSrgb: gl.getUniformLocation(program, "uFgSrgb"),
      uPaperL: gl.getUniformLocation(program, "uPaperL"),
      uInkL: gl.getUniformLocation(program, "uInkL"),
      uWipePos: gl.getUniformLocation(program, "uWipePos"),
      uBeamOpacity: gl.getUniformLocation(program, "uBeamOpacity"),
      uPaperWindow: gl.getUniformLocation(program, "uPaperWindow"),
      uNoteWindow: gl.getUniformLocation(program, "uNoteWindow"),
      uPhotoRect: gl.getUniformLocation(program, "uPhotoRect"),
      uSelectRect: gl.getUniformLocation(program, "uSelectRect"),
      uDimOutside: gl.getUniformLocation(program, "uDimOutside"),
      uCompileT: gl.getUniformLocation(program, "uCompileT"),
    };

    // Exact #18181b bg, #f4f4f5 fg, paperL = 1.0, inkL = 0.0 (matching src/recolor.rs)
    this.state = {
      bgSrgb: [0x18 / 255, 0x18 / 255, 0x1b / 255],
      fgSrgb: [0xf4 / 255, 0xf4 / 255, 0xf5 / 255],
      paperL: 1.0,
      inkL: 0.0,
      wipePos: 0.49,
      beamOpacity: 1.0,
      paperWindow: [...PAPER_METRICS.fullWindow],
      noteWindow: [0.02, 0.02, 0.96, 0.98],
      photoRect: [...PAPER_METRICS.photoRect],
      selectRect: [...PAPER_METRICS.eqSelectRect],
      dimOutside: 0.0,
      compileT: 0.0,
    };
  }

  private async uploadTexture(tex: WebGLTexture, url: string): Promise<void> {
    const img = new Image();
    img.decoding = "async";
    img.src = url;
    await img.decode();
    const gl = this.gl;
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, img);
    gl.generateMipmap(gl.TEXTURE_2D);
    gl.texParameteri(
      gl.TEXTURE_2D,
      gl.TEXTURE_MIN_FILTER,
      gl.LINEAR_MIPMAP_LINEAR,
    );
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    const aniso = gl.getExtension("EXT_texture_filter_anisotropic");
    if (aniso) {
      const max = gl.getParameter(aniso.MAX_TEXTURE_MAX_ANISOTROPY_EXT);
      gl.texParameterf(
        gl.TEXTURE_2D,
        aniso.TEXTURE_MAX_ANISOTROPY_EXT,
        Math.min(8, max),
      );
    }
  }

  async loadBoth(paperUrl: string, noteUrl: string): Promise<void> {
    await Promise.all([
      this.uploadTexture(this.texPaper, paperUrl),
      this.uploadTexture(this.texNote, noteUrl),
    ]);
    this.ready = true;
    this.resize();
    this.render();
  }

  resize(maxDpr = 2): void {
    const rect = this.canvas.getBoundingClientRect();
    const dpr = Math.min(window.devicePixelRatio || 1, maxDpr);
    const w = Math.max(1, Math.round(rect.width * dpr));
    const h = Math.max(1, Math.round(rect.height * dpr));
    if (this.canvas.width !== w || this.canvas.height !== h) {
      this.canvas.width = w;
      this.canvas.height = h;
    }
  }

  render(): void {
    if (!this.ready) return;
    const gl = this.gl;
    const w = this.canvas.width;
    const h = this.canvas.height;
    if (w <= 1 || h <= 1) return;

    gl.viewport(0, 0, w, h);
    gl.useProgram(this.program);
    gl.bindVertexArray(this.vao);

    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.texPaper);
    gl.uniform1i(this.uniforms.uTexPaper, 0);

    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_2D, this.texNote);
    gl.uniform1i(this.uniforms.uTexNote, 1);

    gl.uniform2f(this.uniforms.uResolution, w, h);
    gl.uniform3fv(this.uniforms.uBgSrgb, this.state.bgSrgb);
    gl.uniform3fv(this.uniforms.uFgSrgb, this.state.fgSrgb);
    gl.uniform1f(this.uniforms.uPaperL, this.state.paperL);
    gl.uniform1f(this.uniforms.uInkL, this.state.inkL);
    gl.uniform1f(this.uniforms.uWipePos, this.state.wipePos);
    gl.uniform1f(this.uniforms.uBeamOpacity, this.state.beamOpacity);
    gl.uniform4fv(this.uniforms.uPaperWindow, this.state.paperWindow);
    gl.uniform4fv(this.uniforms.uNoteWindow, this.state.noteWindow);
    gl.uniform4fv(this.uniforms.uPhotoRect, this.state.photoRect);
    gl.uniform4fv(this.uniforms.uSelectRect, this.state.selectRect);
    gl.uniform1f(this.uniforms.uDimOutside, this.state.dimOutside);
    gl.uniform1f(this.uniforms.uCompileT, this.state.compileT);

    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
  }

  destroy(): void {
    const gl = this.gl;
    gl.deleteTexture(this.texPaper);
    gl.deleteTexture(this.texNote);
    gl.deleteVertexArray(this.vao);
    gl.deleteProgram(this.program);
  }
}
