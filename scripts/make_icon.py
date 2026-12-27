"""Draws the BlueSync icon (five sound bars) for the app and Android. Needs Pillow."""
from pathlib import Path
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
S = 1024


def draw(rounded):
    im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    d.rounded_rectangle((0, 0, S - 1, S - 1), radius=230 if rounded else 0, fill="#0b8468")
    for i, h in enumerate([220, 420, 600, 420, 220]):
        x = 232 + i * 120
        d.rounded_rectangle((x, (S - h) / 2, x + 80, (S + h) / 2), radius=40, fill="white")
    return im


assets = ROOT / "crates/ui/assets"
icon = draw(True)
icon.resize((256, 256), Image.LANCZOS).save(assets / "icon.png")
icon.save(assets / "icon.ico", sizes=[(n, n) for n in (16, 24, 32, 48, 64, 128, 256)])
res = ROOT / "android/app/src/main/res/mipmap-xxxhdpi"
res.mkdir(parents=True, exist_ok=True)
icon.resize((192, 192), Image.LANCZOS).save(res / "ic_launcher.png")
