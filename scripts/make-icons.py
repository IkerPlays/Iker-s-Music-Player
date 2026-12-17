# Genera todos los iconos desde scripts/icon.svg (pip install cairosvg pillow).
import io, pathlib
import cairosvg
from PIL import Image, ImageDraw

root = pathlib.Path(__file__).resolve().parent.parent
png = cairosvg.svg2png(url=str(root / 'scripts/icon.svg'), output_width=1024, output_height=1024)
base = Image.open(io.BytesIO(png)).convert('RGBA')

def save(img, path, size):
    path.parent.mkdir(parents=True, exist_ok=True)
    img.resize((size, size), Image.LANCZOS).save(path)

save(base, root / 'build/icon.png', 1024)
save(base, root / 'app/img/icon.png', 192)
base.save(root / 'build/icon.ico', sizes=[(s, s) for s in (16, 24, 32, 48, 64, 128, 256)])

res = root / 'android/app/src/main/res'
for name, k in {'mdpi': 1, 'hdpi': 1.5, 'xhdpi': 2, 'xxhdpi': 3, 'xxxhdpi': 4}.items():
    d = res / f'mipmap-{name}'
    save(base, d / 'ic_launcher.png', int(48 * k))
    mask = Image.new('L', (1024, 1024), 0)
    ImageDraw.Draw(mask).ellipse((0, 0, 1023, 1023), fill=255)
    rnd = base.copy(); rnd.putalpha(mask)
    save(rnd, d / 'ic_launcher_round.png', int(48 * k))
    fg = Image.new('RGBA', (1024, 1024), (0, 0, 0, 0))
    fg.alpha_composite(base.resize((660, 660), Image.LANCZOS), (182, 182))
    save(fg, d / 'ic_launcher_foreground.png', int(108 * k))
