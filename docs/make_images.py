"""Makes the README images and Microsoft Store screenshots from Hush's own
--shots renders. Run by .github/workflows/images.yml:

    python docs/make_images.py prepare <shots dir>   # test pictures for the shots
    hush.exe --shots <shots dir>                      # with HUSH_SHOT_SCALE=2
    python docs/make_images.py build <shots dir> <out dir>
"""
import os
import struct
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

# ---------------------------------------------------------------- helpers

def load(path):
    """Hush's --shots BMPs: 32-bit premultiplied BGRA."""
    b = open(path, "rb").read()
    off = struct.unpack_from("<I", b, 10)[0]
    w, h = struct.unpack_from("<ii", b, 18)
    a = np.frombuffer(b, dtype=np.uint8, count=w * abs(h) * 4, offset=off).reshape(abs(h), w, 4).astype(np.float32)
    if h > 0:
        a = a[::-1]
    al = a[..., 3:4]
    rgb = np.where(al > 0, a[..., 2::-1] * 255.0 / np.maximum(al, 1), 0)
    return Image.fromarray(np.concatenate([np.clip(rgb, 0, 255), al], axis=2).astype(np.uint8), "RGBA")


def crop_alpha(im, pad=0):
    bb = im.getchannel("A").point(lambda v: 255 if v > 2 else 0).getbbox()
    return im.crop((max(0, bb[0] - pad), max(0, bb[1] - pad), min(im.width, bb[2] + pad), min(im.height, bb[3] + pad)))


def scaled(im, k):
    return im.resize((round(im.width * k), round(im.height * k)), Image.LANCZOS)


def font(bold, size):
    for p in ([r"C:\Windows\Fonts\segoeuib.ttf"] if bold else [r"C:\Windows\Fonts\segoeui.ttf"]) + ["/usr/share/fonts/truetype/dejavu/DejaVuSans%s.ttf" % ("-Bold" if bold else "")]:
        if os.path.exists(p):
            return ImageFont.truetype(p, size)
    return ImageFont.load_default()


def backdrop(W, H, blur):
    bg = Image.new("RGB", (W, H))
    d = ImageDraw.Draw(bg)
    for y in range(H):
        t = y / H
        d.line((0, y, W, y), fill=(int(214 - 20 * t), int(205 - 10 * t), int(240 - 6 * t)))
    blob = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    bd = ImageDraw.Draw(blob)
    bd.ellipse((-0.16 * W, -0.19 * H, 0.42 * W, 0.6 * H), fill=(247, 185, 211, 150))
    bd.ellipse((0.57 * W, -0.28 * H, 1.15 * W, 0.51 * H), fill=(191, 227, 248, 160))
    bd.ellipse((0.18 * W, 0.56 * H, 0.7 * W, 1.3 * H), fill=(218, 185, 214, 120))
    bg = bg.convert("RGBA")
    bg.alpha_composite(blob.filter(ImageFilter.GaussianBlur(blur)))
    return bg

# ---------------------------------------------------------------- prepare

def prepare(shots):
    """Sample pictures used by the shots: a chat-app logo and a friend's photo."""
    os.makedirs(shots, exist_ok=True)
    S = 512
    im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    grad = Image.new("RGBA", (S, S))
    gd = ImageDraw.Draw(grad)
    for y in range(S):
        t = y / S
        gd.line((0, y, S, y), fill=(int(150 + 97 * t), int(140 + 20 * t), int(235 - 25 * t), 255))
    mask = Image.new("L", (S, S), 0)
    md = ImageDraw.Draw(mask)
    md.rounded_rectangle((40, 60, 472, 380), 110, fill=255)
    md.polygon([(130, 360), (110, 470), (230, 370)], fill=255)
    im.paste(grad, (0, 0), mask)
    d = ImageDraw.Draw(im)
    for cx in (160, 256, 352):
        d.ellipse((cx - 30, 190, cx + 30, 250), fill=(255, 255, 255, 255))
    im.resize((128, 128), Image.LANCZOS).save(os.path.join(shots, "gif-logo.png"))

    im = Image.new("RGB", (S, S))
    d = ImageDraw.Draw(im)
    for y in range(S):
        d.line((0, y, S, y), fill=(int(253 - y * 0.05), int(214 - y * 0.06), int(200 + y * 0.04)))
    d.ellipse((96, 330, 416, 700), fill=(120, 110, 190))
    d.rectangle((222, 250, 290, 350), fill=(205, 150, 120))
    d.ellipse((166, 110, 346, 300), fill=(224, 172, 140))
    d.pieslice((150, 80, 362, 300), 180, 360, fill=(60, 40, 45))
    d.rectangle((150, 185, 180, 330), fill=(60, 40, 45))
    d.rectangle((332, 185, 362, 330), fill=(60, 40, 45))
    d.ellipse((215, 195, 235, 215), fill=(60, 40, 45))
    d.ellipse((277, 195, 297, 215), fill=(60, 40, 45))
    d.arc((226, 220, 286, 260), 20, 160, fill=(170, 90, 90), width=6)
    im.filter(ImageFilter.GaussianBlur(1.2)).resize((256, 256), Image.LANCZOS).save(os.path.join(shots, "gif-photo.jpg"), quality=92)

# ---------------------------------------------------------------- build

def demo_gif(D, out):
    K = 0.75
    L = lambda n: scaled(load(os.path.join(D, n + ".bmp")), K)
    card, hover, hreply = L("gif-card"), L("gif-hover"), L("gif-hover-reply")
    types = [L("gif-type-%02d" % k) for k in range(100) if os.path.exists(os.path.join(D, "gif-type-%02d.bmp" % k))]
    sending, sent = L("gif-sending"), L("gif-sent")
    W, H = 760, 430
    bg = backdrop(W, H, 60)
    tb = Image.new("RGBA", (W, 34), (255, 255, 255, 120))
    bg.alpha_composite(tb, (0, H - 34))
    td = ImageDraw.Draw(bg)
    cols = [(247, 185, 211), (209, 195, 235), (191, 227, 248), (218, 185, 214), (253, 208, 223)]
    for i, x in enumerate(range(W // 2 - 90, W // 2 + 100, 38)):
        td.rounded_rectangle((x, H - 27, x + 20, H - 7), 5, fill=cols[i % 5])
    td.text((W - 58, H - 26), "7:02", fill=(60, 50, 70), font=font(False, 14))
    # cards arrive at the top centre of the screen (position "top-center")
    TOP = 6
    place = lambda img: ((W - img.width) // 2, TOP)

    def cursor(fr, x, y, down=False):
        s = 0.85 if down else 1.0
        pts = [(x + px * s * 1.15, y + py * s * 1.15) for px, py in [(0, 0), (0, 17), (4.5, 13), (7.5, 20), (10, 19), (7, 12.5), (12.5, 12.5)]]
        ImageDraw.Draw(fr).polygon(pts, fill=(255, 255, 255), outline=(30, 25, 35))

    def scene(c=None, alpha=1.0, dy=0, cur=None, down=False):
        fr = bg.copy()
        if c is not None:
            img = c
            if alpha < 1:
                img = c.copy()
                img.putalpha(c.getchannel("A").point(lambda v: int(v * alpha)))
            x, y = place(c)
            y = int(y + dy)
            if y < 0:
                # sliding in from above the screen: only the visible part
                img = img.crop((0, -y, img.width, img.height))
                y = 0
            fr.alpha_composite(img, (int(x), y))
        if cur:
            cursor(fr, *cur, down=down)
        return fr

    frames, durs = [], []
    add = lambda img, ms: (frames.append(img.convert("RGB")), durs.append(ms))
    ease = lambda t: 1 - (1 - t) ** 3
    add(scene(), 500)
    for i in range(1, 11):
        t = ease(i / 10)
        add(scene(card, alpha=min(1, t * 1.4), dy=-(1 - t) * card.height * 0.9), 33)
    add(scene(card), 700)
    cx0, cy0 = W // 2 - 140, H - 120
    cx1, cy1 = place(card)[0] + 300, place(card)[1] + 70
    for i in range(1, 11):
        t = ease(i / 10)
        add(scene(card, cur=(cx0 + (cx1 - cx0) * t, cy0 + (cy1 - cy0) * t)), 33)
    for i in range(1, 5):
        t = i / 4
        fr = Image.blend(scene(card, alpha=1 - t), scene(hover, alpha=t), t)
        cursor(fr, cx1, place(hover)[1] + 70)
        add(fr, 40)
    add(scene(hover, cur=(cx1, place(hover)[1] + 70)), 500)
    rx, ry = place(hreply)[0] + 200, place(hreply)[1] + int(hreply.height * 0.79)
    sx, sy = cx1, place(hover)[1] + 70
    for i in range(1, 9):
        t = ease(i / 8)
        add(scene(hover if i < 5 else hreply, cur=(sx + (rx - sx) * t, sy + (ry - sy) * t)), 33)
    add(scene(hreply, cur=(rx, ry)), 250)
    add(scene(hreply, cur=(rx, ry), down=True), 120)
    for k, ti in enumerate(types):
        add(scene(ti, cur=(rx, ry)), 110 if k < len(types) - 1 else 650)
    add(scene(sending, cur=(rx, ry)), 280)
    add(scene(sent, cur=(rx, ry)), 1100)
    for i in range(1, 8):
        t = i / 7
        add(scene(sent, alpha=1 - t, dy=-t * 30), 33)
    add(scene(), 600)
    sample = Image.new("RGB", (W, H * 4))
    for i, j in enumerate([12, 30, 40, len(frames) - 10]):
        sample.paste(frames[j], (0, H * i))
    pal = sample.quantize(colors=255, method=Image.Quantize.MEDIANCUT)
    q = [f.quantize(palette=pal, dither=Image.Dither.NONE) for f in frames]
    q[0].save(out, save_all=True, append_images=q[1:], duration=durs, loop=0, optimize=True, disposal=1)


def build(D, out):
    os.makedirs(out, exist_ok=True)
    docs, store = os.path.join(out, "docs"), os.path.join(out, "store")
    os.makedirs(docs, exist_ok=True)
    os.makedirs(store, exist_ok=True)
    demo_gif(D, os.path.join(docs, "hush-demo.gif"))
    menu = crop_alpha(load(os.path.join(D, "menu.bmp")), 4)
    menu.save(os.path.join(docs, "menu.png"), optimize=True)
    cust = crop_alpha(load(os.path.join(D, "settings-0.bmp")), 4)
    scaled(cust, 0.6).save(os.path.join(docs, "customise.png"), optimize=True)
    cards = [scaled(crop_alpha(load(os.path.join(D, "skin-%d.bmp" % i)), 2), 0.6) for i in range(9)]
    cw, gap, cols = max(c.width for c in cards), 14, 3
    rh = [max(c.height for c in cards[r * cols:(r + 1) * cols]) for r in range(3)]
    skins = Image.new("RGBA", (cols * cw + (cols - 1) * gap, sum(rh) + 2 * gap), (0, 0, 0, 0))
    y = 0
    for r in range(3):
        for c in range(cols):
            im = cards[r * cols + c]
            skins.alpha_composite(im, (c * (cw + gap) + (cw - im.width) // 2, y + (rh[r] - im.height) // 2))
        y += rh[r] + gap
    skins.save(os.path.join(docs, "skins.png"), optimize=True)

    # extras: the OTP Copy button, and the Auto skin in light/dark
    def grid(names, cols, k):
        ims = [scaled(crop_alpha(load(os.path.join(D, n + ".bmp")), 2), k) for n in names]
        cw = max(i.width for i in ims)
        rows = [ims[r:r + cols] for r in range(0, len(ims), cols)]
        rh = [max(i.height for i in r) for r in rows]
        g = Image.new("RGBA", (cols * cw + (cols - 1) * gap, sum(rh) + gap * (len(rows) - 1)), (0, 0, 0, 0))
        y = 0
        for r, row in enumerate(rows):
            for c, im in enumerate(row):
                g.alpha_composite(im, (c * (cw + gap) + (cw - im.width) // 2, y + (rh[r] - im.height) // 2))
            y += rh[r] + gap
        return g
    grid(["otp-hover", "otp-copied"], 2, 0.6).save(os.path.join(docs, "otp.png"), optimize=True)
    grid(["auto-light-blue", "auto-dark-blue", "auto-light-rose", "auto-dark-rose"], 2, 0.6).save(os.path.join(docs, "auto-skin.png"), optimize=True)
    crop_alpha(load(os.path.join(D, "menu-update.bmp")), 4).save(os.path.join(docs, "menu-update.png"), optimize=True)

    # Store screenshots, 1920x1080
    W, H = 1920, 1080
    big, small = font(True, 56), font(False, 30)

    def shot(n, a, b, draw):
        s = backdrop(W, H, 120)
        d = ImageDraw.Draw(s)
        d.text((90, 80), a, fill=(42, 34, 51), font=big)
        d.text((92, 160), b, fill=(90, 74, 100), font=small)
        draw(s)
        s.convert("RGB").save(os.path.join(store, "store-%d.png" % n), optimize=True)

    def s1(s):
        c = scaled(load(os.path.join(D, "gif-type-%02d.bmp" % (len([f for f in os.listdir(D) if f.startswith("gif-type-")]) - 1))), 1.25)
        c2 = scaled(load(os.path.join(D, "gif-card.bmp")), 1.25)
        s.alpha_composite(c, (W - c.width - 80, H - c.height - 80))
        s.alpha_composite(c2, (W - c2.width - 80, H - c.height - 80 - c2.height + 10))

    def s2(s):
        k = min((W - 180) / skins.width, (H - 330) / skins.height)
        sk = scaled(skins, k)
        s.alpha_composite(sk, ((W - sk.width) // 2, 280))

    def s3(s):
        k = min((W - 200) / cust.width, (H - 300) / cust.height)
        cu = scaled(cust, k)
        s.alpha_composite(cu, ((W - cu.width) // 2, 250))

    def s4(s):
        k = (H - 300) / menu.height
        m = scaled(menu, k)
        s.alpha_composite(m, (W - m.width - 160, 250))
        av = scaled(load(os.path.join(D, "gif-sent.bmp")), 1.1)
        s.alpha_composite(av, (120, H - av.height - 120))

    # the island: small pill, open song and a ringing call
    isl = [crop_alpha(load(os.path.join(D, n + ".bmp")), 2) for n in ("island-small", "island-open", "island-call")]
    iw = max(i.width for i in isl)
    stack = Image.new("RGBA", (iw, sum(i.height for i in isl) + 2 * gap), (0, 0, 0, 0))
    y = 0
    for im in isl:
        stack.alpha_composite(im, ((iw - im.width) // 2, y))
        y += im.height + gap
    scaled(stack, 0.6).save(os.path.join(docs, "island.png"), optimize=True)
    hist = crop_alpha(load(os.path.join(D, "settings-7.bmp")), 4)
    scaled(hist, 0.6).save(os.path.join(docs, "history.png"), optimize=True)

    def s5(s):
        d = ImageDraw.Draw(s)
        lab = font(False, 26)
        grey = (90, 74, 100)
        pill, open_, call_ = isl
        # the two big cards side by side, sized to fit with room at the edges
        gap_x = 90
        k = min(1.3, (W - 2 * 150 - gap_x) / (open_.width + call_.width))
        pill, open_, call_ = (scaled(i, k) for i in (pill, open_, call_))
        row_w = open_.width + gap_x + call_.width
        ch = max(open_.height, call_.height)
        block = pill.height + 46 + 70 + ch + 46
        top = 250 + max(0, (H - 250 - 40 - block) // 2)
        # the small pill, as it sits at the top of the screen while a song plays
        s.alpha_composite(pill, ((W - pill.width) // 2, top))
        t = "While a song plays: a small pill, out of the way"
        tw = d.textlength(t, font=lab)
        d.text(((W - tw) / 2, top + pill.height + 14), t, fill=grey, font=lab)
        y0 = top + pill.height + 46 + 70
        x0 = (W - row_w) // 2
        x1 = x0 + open_.width + gap_x
        s.alpha_composite(open_, (x0, y0 + (ch - open_.height) // 2))
        s.alpha_composite(call_, (x1, y0 + (ch - call_.height) // 2))
        for x, w, txt in ((x0, open_.width, "Rest the mouse on it: play, skip, shuffle, seek"), (x1, call_.width, "Calls ring here with Answer and Decline")):
            tw = d.textlength(txt, font=lab)
            d.text((x + (w - tw) / 2, y0 + ch + 16), txt, fill=grey, font=lab)

    shot(1, "Reply right from the card", "Type and press Enter. No Notification Center, no app switching.", s1)
    shot(2, "9 skins, or make your own", "Pastel, Midnight, Glass, Neon, Mono and more. Every colour and corner is yours.", s2)
    shot(5, "Music and calls, on the island", "A little notch at the top. Clicks pass through it, and it hides in full screen.", s5)
    shot(3, "Customise everything, live", "Layout, fonts, colours, animations, sounds and per-app rules, with a live preview.", s3)
    shot(4, "A pastel tray menu", "Your 3 favourite skins, drag cards anywhere, History one click away.", s4)
    for root, _, files in os.walk(out):
        for f in files:
            print(os.path.join(root, f), os.path.getsize(os.path.join(root, f)))


if __name__ == "__main__":
    if sys.argv[1] == "prepare":
        prepare(sys.argv[2])
    else:
        build(sys.argv[2], sys.argv[3])
