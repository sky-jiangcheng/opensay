"""把 opensay-icon.svg 的几何参数用 Pillow 渲染成 PNG。

SVG 是设计源文件；本脚本用于在没有 SVG 渲染器的环境里导出位图，
两者共用同一套坐标（1024 基准 + 4x 超采样抗锯齿）。
"""
from __future__ import annotations

from PIL import Image, ImageDraw

SIZE = 1024
SS = 4  # 超采样倍率


def lerp(a, b, t):
    return tuple(round(a[i] + (b[i] - a[i]) * t) for i in range(3))


def diagonal_gradient(w: int, h: int, c0, c1) -> Image.Image:
    img = Image.new("RGB", (w, h))
    px = img.load()
    denom = (w - 1) + (h - 1)
    for y in range(h):
        for x in range(w):
            px[x, y] = lerp(c0, c1, (x + y) / denom)
    return img


def vertical_gradient(w: int, h: int, c0, c1) -> Image.Image:
    img = Image.new("RGB", (w, h))
    px = img.load()
    for y in range(h):
        c = lerp(c0, c1, y / max(1, h - 1))
        for x in range(w):
            px[x, y] = c
    return img


def build() -> Image.Image:
    s = SIZE * SS

    def sc(v):
        return round(v * SS)

    # 1. 底：渐变 + 圆角遮罩
    bg = diagonal_gradient(s, s, (0xFF, 0x8A, 0x6B), (0xF2, 0x50, 0x2F))
    mask = Image.new("L", (s, s), 0)
    ImageDraw.Draw(mask).rounded_rectangle([0, 0, s - 1, s - 1], radius=sc(230), fill=255)
    canvas = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    canvas.paste(bg, (0, 0), mask)

    draw = ImageDraw.Draw(canvas)

    # 2. 白色气泡 + 尾巴
    draw.rounded_rectangle(
        [sc(232), sc(280), sc(232 + 560), sc(280 + 380)],
        radius=sc(108),
        fill=(255, 255, 255, 255),
    )
    draw.polygon(
        [(sc(366), sc(596)), (sc(512), sc(596)), (sc(344), sc(800))],
        fill=(255, 255, 255, 255),
    )

    # 3. 声波柱（竖向渐变）
    bars = [
        (370, 410, 44, 120),
        (450, 370, 44, 200),
        (530, 340, 44, 260),
        (610, 390, 44, 160),
    ]
    for x, y, w, h in bars:
        bw, bh = sc(w), sc(h)
        grad = vertical_gradient(bw, bh, (0xFF, 0x6B, 0x4A), (0xF2, 0x50, 0x2F))
        bmask = Image.new("L", (bw, bh), 0)
        ImageDraw.Draw(bmask).rounded_rectangle([0, 0, bw - 1, bh - 1], radius=sc(22), fill=255)
        canvas.paste(grad, (sc(x), sc(y)), bmask)

    return canvas.resize((SIZE, SIZE), Image.LANCZOS)


if __name__ == "__main__":
    out = "opensay-icon.png"
    build().save(out)
    print("saved", out)
