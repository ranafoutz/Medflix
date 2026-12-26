# Dessine les écrans de l'installateur (style astrolabe), à 100, 125, 150 et 200 %.
# À lancer depuis ce dossier après un changement de dessin : python3 dessiner.py (Pillow).
import math, os, random
from PIL import Image, ImageDraw, ImageFont, ImageFilter

W, H = 600, 440
INK = (232, 224, 204)
BACK = (5, 5, 6)
OUT = "ecrans"
os.makedirs(OUT, exist_ok=True)
FONT = "polices/barlow-semi-condensed-latin-%d-normal.woff"

def tone(a):
    return tuple(round(b + (i - b) * a) for i, b in zip(INK, BACK))

class Plate:
    def __init__(self, k):  # k = pixels par unité, dessin suréchantillonné
        self.k = k
        self.im = Image.new("RGB", (round(W * k), round(H * k)), BACK)
        self.d = ImageDraw.Draw(self.im)
    def p(self, *v):
        return [x * self.k for x in v]
    def width(self, w):
        return max(1, round(w * self.k))
    def line(self, pts, a, w=0.8):
        self.d.line([(x * self.k, y * self.k) for x, y in pts], fill=tone(a), width=self.width(w))
    def dot(self, x, y, r, a):
        self.d.ellipse(self.p(x - r, y - r, x + r, y + r), fill=tone(a))
    def ring(self, x, y, rx, a, ry=None, angle=0, w=0.8):
        ry = ry or rx
        c, s = math.cos(angle), math.sin(angle)
        pts = []
        for i in range(241):
            t = i / 240 * 2 * math.pi
            u, v = math.cos(t) * rx, math.sin(t) * ry
            pts.append((x + u * c - v * s, y + u * s + v * c))
        self.line(pts, a, w)
    def rect(self, box, a, w=0.8, fill=None):
        self.d.rectangle(self.p(*box), outline=tone(a), width=self.width(w), fill=fill)
    def text(self, x, y, value, size, a=1.0, weight=300, space=0.0, color=None):
        font = ImageFont.truetype(FONT % weight, round(size * self.k))
        gap = space * size * self.k
        total = sum(font.getlength(c) for c in value) + gap * (len(value) - 1)
        cx = x * self.k - total / 2
        for c in value:
            self.d.text((cx, y * self.k), c, font=font, fill=color or tone(a), anchor="lm")
            cx += font.getlength(c) + gap

def sky(g):
    rnd = random.Random(41)
    for _ in range(150):
        x, y, r, a = rnd.uniform(18, W - 18), rnd.uniform(18, H - 18), 0.3 + rnd.random() ** 3 * 1.1, rnd.uniform(0.12, 0.6)
        if not (80 < x < W - 80 and y > 282):  # rien derrière les textes
            g.dot(x, y, r, a)
    # Cadre double et ornements d'angle
    g.rect((8, 8, W - 8, H - 8), 0.5)
    g.rect((13, 13, W - 13, H - 13), 0.18)
    for x in (8, W - 8):
        for y in (8, H - 8):
            g.d.ellipse(g.p(x - 5.5, y - 5.5, x + 5.5, y + 5.5), fill=BACK, outline=tone(0.9), width=g.width(0.8))
            g.dot(x, y, 1.9, 0.95)

def astrolabe(g, cx, cy):
    g.ring(cx, cy, 214, 0.10, 62, -0.06)
    g.ring(cx, cy, 168, 0.07, 82, 0.09)
    g.line([(34, cy), (cx - 108, cy)], 0.18)
    g.line([(cx + 108, cy), (W - 34, cy)], 0.18)
    g.line([(cx, 24), (cx, cy - 108)], 0.26)
    g.ring(cx, 34, 3.2, 0.7)
    g.ring(cx, cy, 106, 0.12)
    g.ring(cx, cy, 90, 0.5)
    g.ring(cx, cy, 76, 0.24)
    for i in range(72):
        t = i / 72 * 2 * math.pi
        far = 100 if i % 18 == 0 else 97 if i % 6 == 0 else 94.5
        g.line([(cx + math.cos(t) * 91.5, cy + math.sin(t) * 91.5), (cx + math.cos(t) * far, cy + math.sin(t) * far)],
               0.5 if i % 6 == 0 else 0.25)
    for angle, a, at in ((0.46, 0.45, 0.25), (-0.46, 0.25, 3.5)):
        g.ring(cx, cy, 134, a, 37, angle)
        u, v = math.cos(at) * 134, math.sin(at) * 37
        g.dot(cx + u * math.cos(angle) - v * math.sin(angle), cy + u * math.sin(angle) + v * math.cos(angle), 3, 0.95)
    tri = [(cx + math.cos(-math.pi / 2 + i * 2 * math.pi / 3) * 90, cy + math.sin(-math.pi / 2 + i * 2 * math.pi / 3) * 90) for i in range(4)]
    g.line(tri, 0.2)
    # Le popcorn au centre, dans un disque noir
    r = 67
    g.d.ellipse(g.p(cx - r, cy - r, cx + r, cy + r), fill=(0, 0, 0), outline=tone(0.75), width=g.width(1))
    size = round(104 * g.k)
    icon = Image.open("../icons/icon.png").convert("RGB").resize((size, size), Image.LANCZOS)
    mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(mask).ellipse((0, 0, size - 1, size - 1), fill=255)
    g.im.paste(icon, (round(cx * g.k - size / 2), round(cy * g.k - size / 2)), mask)

def button(g, box, label, hot):
    x0, y0, x1, y1 = box
    mid = (y0 + y1) / 2
    g.rect(box, 0.85, 1, fill=tone(1) if hot else BACK)
    g.rect((x0 + 3.5, y0 + 3.5, x1 - 3.5, y1 - 3.5), 0.3, fill=None) if not hot else None
    for x, way in ((x0, -1), (x1, 1)):
        g.line([(x + way * 4, mid), (x + way * 34, mid)], 0.5)
        g.dot(x + way * 38, mid, 2, 0.9)
    g.text((x0 + x1) / 2, mid, label, 15, weight=500, space=0.34, color=BACK if hot else INK)

def close(g, hot):
    x, y = 568, 34
    g.d.ellipse(g.p(x - 12, y - 12, x + 12, y + 12), fill=tone(1) if hot else BACK, outline=tone(0.7), width=g.width(0.9))
    for s in (1, -1):
        g.d.line(g.p(x - 4, y - 4 * s, x + 4, y + 4 * s), fill=BACK if hot else INK, width=g.width(1.1))

def title(g, main, sub):
    g.text(W / 2, 308, main, 34, space=0.42)
    g.text(W / 2, 340, sub, 12.5, 0.62, space=0.38)

def screen(name, state, k):
    g = Plate(k)
    sky(g)
    astrolabe(g, W / 2, 162)
    if name == "accueil":
        title(g, "MEDFLIX", "CINÉMATHÈQUE PERSONNELLE")
        button(g, (212, 366, 388, 404), "INSTALLER", state == "main")
        close(g, state == "x")
        g.text(W / 2, 416, "OneDrive sera ajouté s'il manque", 10.5, 0.8, weight=500, space=0.08)
    elif name == "install":
        title(g, "INSTALLATION", "UN INSTANT")
        # Rail gradué ; la barre de progression de Windows vient dans l'ouverture.
        g.rect((146, 374, 454, 388), 0.55)
        for i in range(31):
            x = 150 + i * 10
            g.line([(x, 370), (x, 364 if i % 5 == 0 else 367)], 0.55 if i % 5 == 0 else 0.25)
            g.line([(x, 392), (x, 398 if i % 5 == 0 else 395)], 0.55 if i % 5 == 0 else 0.25)
        for x in (120, 480):
            g.ring(x, 381, 10, 0.6)
            g.ring(x, 381, 16, 0.4, 4.5, 0.5 if x < 300 else -0.5)
            g.dot(x, 381, 1.8, 0.95)
    else:
        title(g, "MEDFLIX EST PRÊT", "BONNE SÉANCE")
        button(g, (200, 364, 400, 402), "LANCER MEDFLIX", state == "main")
        close(g, state == "x")
        g.text(W / 2, 420, "FERMER", 10.5, 1.0 if state == "later" else 0.55, space=0.34)
    return g.im

SCREENS = {"accueil": ["", "main", "x"], "install": [""], "fin": ["", "main", "x", "later"]}
for scale in (100, 125, 150, 200):
    size = (W * scale // 100, H * scale // 100)
    for name, states in SCREENS.items():
        for state in states:
            im = screen(name, state, scale / 100 * 3).resize(size, Image.LANCZOS)
            suffix = "-" + state if state else ""
            # 256 teintes suffisent (noir → ivoire) : fichiers trois fois plus légers.
            im = im.quantize(256, dither=Image.Dither.NONE)
            im.save(f"{OUT}/{name}{suffix}-{scale}.bmp")
