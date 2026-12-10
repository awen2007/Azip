from pathlib import Path
import subprocess

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parents[1]
ICONS = ROOT / "src-tauri" / "icons"
DESIGN = ROOT / "design" / "azip-icons"
ICONSET = DESIGN / "AZip.iconset"
SIZE = 1024
SCALE = 4
WHITE = (255, 255, 255, 245)
BLUE = (23, 104, 199, 255)


def cubic(p0, p1, p2, p3, steps=28):
    points = []
    for index in range(1, steps + 1):
        t = index / steps
        u = 1 - t
        points.append((
            u**3 * p0[0] + 3 * u * u * t * p1[0] + 3 * u * t * t * p2[0] + t**3 * p3[0],
            u**3 * p0[1] + 3 * u * u * t * p1[1] + 3 * u * t * t * p2[1] + t**3 * p3[1],
        ))
    return points


def scaled_points(points):
    return [(round(x * SCALE), round(y * SCALE)) for x, y in points]


def squircle_points():
    points = [(256, 0), (768, 0)]
    points += cubic((768, 0), (909, 0), (1024, 115), (1024, 256))
    points.append((1024, 768))
    points += cubic((1024, 768), (1024, 909), (909, 1024), (768, 1024))
    points.append((256, 1024))
    points += cubic((256, 1024), (115, 1024), (0, 909), (0, 768))
    points.append((0, 256))
    points += cubic((0, 256), (0, 115), (115, 0), (256, 0))
    return points


def bracket_points(x, mirrored=False):
    local = [(300, 0), (180, 0)]
    local += cubic((180, 0), (80, 0), (0, 80), (0, 180))
    local.append((0, 420))
    local += cubic((0, 420), (0, 520), (80, 600), (180, 600))
    local += [(300, 600), (300, 480), (210, 480)]
    local += cubic((210, 480), (170, 480), (140, 450), (140, 410))
    local.append((140, 190))
    local += cubic((140, 190), (140, 150), (170, 120), (210, 120))
    local += [(300, 120)]
    points = []
    for px, py in local:
        px = px * 0.96
        if mirrored:
            px = 288 - px
        points.append((x + px, 212 + py))
    return points


def rounded(draw, box, radius, fill):
    draw.rounded_rectangle(tuple(round(v * SCALE) for v in box), radius=round(radius * SCALE), fill=fill)


def make_background():
    axis = np.linspace(0, 1, SIZE, dtype=np.float32)
    t = np.clip(((1 - axis)[None, :] + axis[:, None]) / 2, 0, 1)
    stops = np.array([0, 0.55, 1], dtype=np.float32)
    colors = np.array([[49, 103, 246], [22, 120, 229], [7, 143, 207]], dtype=np.float32)
    rgb = np.empty((SIZE, SIZE, 3), dtype=np.uint8)
    for channel in range(3):
        values = np.interp(t, stops, colors[:, channel])
        rgb[:, :, channel] = values.astype(np.uint8)
    alpha = np.full((SIZE, SIZE, 1), 255, dtype=np.uint8)
    base = Image.fromarray(np.concatenate((rgb, alpha), axis=2), "RGBA")

    yy, xx = np.mgrid[0:SIZE, 0:SIZE].astype(np.float32)
    dx = (xx - 512) / 412
    dy = (yy - 235) / 215
    distance = np.sqrt(dx * dx + dy * dy)
    light_alpha = (np.clip(1 - distance, 0, 1) * 36).astype(np.uint8)
    light = np.zeros((SIZE, SIZE, 4), dtype=np.uint8)
    light[:, :, :3] = 255
    light[:, :, 3] = light_alpha
    base = Image.alpha_composite(base, Image.fromarray(light, "RGBA"))
    return base.resize((SIZE * SCALE, SIZE * SCALE), Image.Resampling.BICUBIC)


def create_master():
    image = Image.new("RGBA", (SIZE * SCALE, SIZE * SCALE), (0, 0, 0, 0))
    mask = Image.new("L", image.size, 0)
    ImageDraw.Draw(mask).polygon(scaled_points(squircle_points()), fill=255)
    image.paste(make_background(), (0, 0), mask)

    bracket_mask = Image.new("L", image.size, 0)
    bracket_draw = ImageDraw.Draw(bracket_mask)
    bracket_draw.polygon(scaled_points(bracket_points(176)), fill=255)
    bracket_draw.polygon(scaled_points(bracket_points(560, mirrored=True)), fill=255)
    shadow_mask = Image.new("L", image.size, 0)
    shadow_mask.paste(bracket_mask, (0, 7 * SCALE))
    shadow_mask = shadow_mask.filter(ImageFilter.GaussianBlur(12 * SCALE))
    shadow = Image.new("RGBA", image.size, (11, 76, 138, 0))
    shadow.putalpha(shadow_mask.point(lambda value: round(value * 36 / 255)))
    image = Image.alpha_composite(image, shadow)

    symbol = Image.new("RGBA", image.size, (0, 0, 0, 0))
    symbol.paste(WHITE, (0, 0), bracket_mask)
    draw = ImageDraw.Draw(symbol)
    rounded(draw, (502, 340, 522, 670), 10, WHITE)
    for index, y in enumerate((365, 413, 461, 509, 557)):
        x = 462 if index % 2 == 0 else 514
        rounded(draw, (x, y, x + 50, y + 18), 7.2, WHITE)
    rounded(draw, (462, 610, 562, 730), 24, WHITE)
    rounded(draw, (495, 640, 529, 680), 10, BLUE)
    return Image.alpha_composite(image, symbol)


def save_png(master, path, size):
    path.parent.mkdir(parents=True, exist_ok=True)
    master.resize((size, size), Image.Resampling.LANCZOS).save(path, optimize=True)


def main():
    ICONS.mkdir(parents=True, exist_ok=True)
    DESIGN.mkdir(parents=True, exist_ok=True)
    ICONSET.mkdir(parents=True, exist_ok=True)
    master = create_master()
    master.save(DESIGN / "azip-icon-b-master.png", optimize=True)
    save_png(master, ICONS / "icon.png", 1024)
    for filename, size in (
        ("32x32.png", 32),
        ("64x64.png", 64),
        ("128x128.png", 128),
        ("128x128@2x.png", 256),
    ):
        save_png(master, ICONS / filename, size)
    for name, size in (
        ("icon_16x16.png", 16),
        ("icon_16x16@2x.png", 32),
        ("icon_32x32.png", 32),
        ("icon_32x32@2x.png", 64),
        ("icon_128x128.png", 128),
        ("icon_128x128@2x.png", 256),
        ("icon_256x256.png", 256),
        ("icon_256x256@2x.png", 512),
        ("icon_512x512.png", 512),
        ("icon_512x512@2x.png", 1024),
    ):
        save_png(master, ICONSET / name, size)
    subprocess.run(["iconutil", "-c", "icns", str(ICONSET), "-o", str(ICONS / "icon.icns")], check=True)
    print(ICONS / "icon.icns")


if __name__ == "__main__":
    main()
