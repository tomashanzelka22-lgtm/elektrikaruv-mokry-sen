"""Vygeneruje ikonu aplikace (assets/icon.png, 1024×1024): blesk + značka trafa."""
import sys
from PIL import Image, ImageDraw, ImageFilter

S = 1024
out = sys.argv[1] if len(sys.argv) > 1 else "assets/icon.png"

img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
# pozadí: zaoblený čtverec s gradientem (macOS mřížka ~ 824 px uvnitř 1024)
pad, r = 100, 185
grad = Image.new("RGBA", (S, S))
gd = ImageDraw.Draw(grad)
for y in range(S):
    t = y / S
    c = (int(18 + 20 * t), int(40 + 30 * t), int(92 + 40 * t), 255)
    gd.line([(0, y), (S, y)], fill=c)
mask = Image.new("L", (S, S), 0)
ImageDraw.Draw(mask).rounded_rectangle([pad, pad, S - pad, S - pad], r, fill=255)
shadow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
ImageDraw.Draw(shadow).rounded_rectangle([pad, pad + 14, S - pad, S - pad + 14], r, fill=(0, 0, 0, 110))
img = Image.alpha_composite(img, shadow.filter(ImageFilter.GaussianBlur(18)))
img.paste(grad, (0, 0), mask)
d = ImageDraw.Draw(img)

# jemná mřížka (schéma) – vlastní vrstva, oříznutá do zaobleného čtverce
grid = Image.new("RGBA", (S, S), (0, 0, 0, 0))
gl = ImageDraw.Draw(grid)
for x in range(pad + 62, S - pad, 62):
    gl.line([(x, pad), (x, S - pad)], fill=(255, 255, 255, 22), width=2)
for y in range(pad + 62, S - pad, 62):
    gl.line([(pad, y), (S - pad, y)], fill=(255, 255, 255, 22), width=2)
clip = Image.new("RGBA", (S, S), (0, 0, 0, 0))
clip.paste(grid, (0, 0), mask)
img = Image.alpha_composite(img, clip)
d = ImageDraw.Draw(img)

# značka trafa: dva protínající se kruhy, vlevo dole
line_c, w = (210, 225, 255, 255), 22
cx, cy, rr = 330, 640, 105
d.line([(cx, 250), (cx, cy - 2 * rr + 30)], fill=line_c, width=w)
d.ellipse([cx - rr, cy - rr - 75, cx + rr, cy + rr - 75], outline=line_c, width=w)
d.ellipse([cx - rr, cy - rr + 75, cx + rr, cy + rr + 75], outline=line_c, width=w)
d.line([(cx, cy + rr + 75), (cx, 790)], fill=line_c, width=w)
# přípojnice dole
d.rounded_rectangle([210, 780, 520, 812], 10, fill=line_c)

# blesk vpravo
bolt = [(660, 205), (480, 560), (610, 560), (530, 830), (790, 430), (650, 430), (740, 205)]
glow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
ImageDraw.Draw(glow).polygon(bolt, fill=(255, 200, 40, 200))
img = Image.alpha_composite(img, glow.filter(ImageFilter.GaussianBlur(28)))
d = ImageDraw.Draw(img)
d.polygon(bolt, fill=(255, 205, 50, 255), outline=(255, 240, 170, 255))

img.save(out)
print(out)
