import math
import struct
import zlib
from pathlib import Path

W, H = 560, 320


def clamp(v: float, lo: float = 0.0, hi: float = 1.0) -> float:
    return lo if v < lo else (hi if v > hi else v)


def write_png(path: Path, width: int, height: int, rgb: bytearray) -> None:
    def chunk(tag: bytes, data: bytes) -> bytes:
        return (
            struct.pack(">I", len(data))
            + tag
            + data
            + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
        )

    raw = bytearray()
    stride = width * 3
    for y in range(height):
        raw.append(0)
        raw.extend(rgb[y * stride : (y + 1) * stride])

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    png = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + chunk(b"IEND", b"")
    )
    path.write_bytes(png)


def render_optical_specimen() -> bytearray:
    """Render a photographic optical prism & warm tungsten studio specimen inset.
    Designed so that if it were naively inverted it would look broken, proving
    hoja's raster photo-masking keeps natural imagery untouched."""
    out = bytearray(W * H * 3)
    for y in range(H):
        v = y / (H - 1)
        for x in range(W):
            u = x / (W - 1)

            # Warm sunlit studio backdrop (soft amber-cream daylight through glass)
            r = 0.14 + 0.24 * math.exp(-((u - 0.28) ** 2 / 0.14 + (v - 0.32) ** 2 / 0.20))
            g = 0.15 + 0.21 * math.exp(-((u - 0.30) ** 2 / 0.16 + (v - 0.36) ** 2 / 0.22))
            b = 0.19 + 0.25 * math.exp(-((u - 0.72) ** 2 / 0.20 + (v - 0.28) ** 2 / 0.25))

            # Diagonal studio desk horizon
            horizon = 0.68 + 0.04 * (u - 0.5)
            if v > horizon:
                dv = (v - horizon) / (1.0 - horizon)
                # Warm walnut / natural drafting surface reflection
                r = r * 0.45 + (0.28 - 0.10 * dv)
                g = g * 0.42 + (0.20 - 0.08 * dv)
                b = b * 0.40 + (0.14 - 0.06 * dv)

            # Caustic optical dispersion beam (prism splitting warm white into R-O-Y-G-B)
            beam_y = 0.56 - 0.36 * (u - 0.22)
            spread = 0.025 + 0.16 * max(0.0, u - 0.24)
            dy = v - beam_y
            if u > 0.22:
                env = math.exp(-(dy * dy) / (2.0 * spread * spread))
                fade = clamp((u - 0.22) / 0.12) * (1.0 - 0.35 * max(0.0, u - 0.75))
                # Chromatic dispersion across dy
                phase = dy / max(spread, 1e-4)
                sr = math.exp(-((phase + 0.95) ** 2) / 0.9) * 0.95
                so = math.exp(-((phase + 0.35) ** 2) / 0.7) * 0.88
                sg = math.exp(-((phase - 0.25) ** 2) / 0.8) * 0.72
                sb = math.exp(-((phase - 0.95) ** 2) / 0.9) * 0.92
                r += (sr + 0.85 * so) * env * fade * 0.92
                g += (0.48 * so + sg + 0.22 * sb) * env * fade * 0.85
                b += (0.15 * sg + sb) * env * fade * 0.95

            # Frosted glass triangular prism body around (0.31, 0.48)
            px, py = (u - 0.29) * 1.45, (v - 0.52)
            in_prism = py < 0.20 and py > -0.26 - 0.72 * px and py > -0.26 + 0.72 * px
            if in_prism:
                edge_dist = min(
                    0.20 - py,
                    py - (-0.26 - 0.72 * px),
                    py - (-0.26 + 0.72 * px),
                )
                rim = math.exp(-edge_dist * 34.0)
                glass = 0.22 + 0.25 * (1.0 - (py + 0.26) / 0.46)
                r = r * 0.65 + glass * 0.98 + rim * 0.45
                g = g * 0.68 + glass * 0.96 + rim * 0.44
                b = b * 0.74 + glass * 1.02 + rim * 0.48

            # Warm tungsten key-light bokeh orb on upper left
            d_key = math.hypot((u - 0.16) * (W / H), v - 0.24)
            key = math.exp(-(d_key * d_key) / 0.032)
            r += key * 0.58
            g += key * 0.42
            b += key * 0.22

            # Subtle photographic film grain (deterministic hash)
            n = math.sin(x * 12.9898 + y * 78.233) * 43758.5453
            grain = ((n - math.floor(n)) - 0.5) * 0.022

            # Gentle filmic S-curve tone map
            def film(c: float) -> int:
                c = clamp(c + grain)
                c = c * c * (3.0 - 2.0 * c) * 0.28 + c * 0.72
                return int(clamp(c) * 255.0 + 0.5)

            idx = (y * W + x) * 3
            out[idx] = film(r)
            out[idx + 1] = film(g)
            out[idx + 2] = film(b)
    return out


if __name__ == "__main__":
    dst = Path(__file__).parent / "photo-inset.png"
    write_png(dst, W, H, render_optical_specimen())
    print(f"wrote {dst} ({W}x{H})")
