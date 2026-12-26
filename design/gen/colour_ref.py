"""Reference implementation of the palette derivation. The TypeScript and Rust
implementations must give the same result; design/vectors/colour.json is generated from this file.

Every decision (gamut, contrast) is taken on the rounded 8-bit colour, on fixed integer step
grids, so the three implementations cannot drift by a floating-point rounding difference.
"""
import functools
import json
import math
import re
from pathlib import Path

PARAMS = json.loads((Path(__file__).resolve().parents[1] / "colour.json").read_text(encoding="utf-8"))
ROLES = ['ground','surface','fill','hairline','text','textSecondary','textDim','accent','onAccent','accentText','focus','positive','warning','danger','onDanger','onPositive','scrim','frame','frameEnd','edge']


def lin(c):
    c /= 255
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4
def unlin(v):
    return 12.92 * v if v <= 0.0031308 else 1.055 * v ** (1 / 2.4) - 0.055
def parse(h):
    if not re.fullmatch(r'#[0-9a-fA-F]{6}', h): raise ValueError(f'base: expected #rrggbb, got {h!r}')
    return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5))
def to_oklch(rgb):
    r, g, b = (lin(c) for c in rgb)
    l = math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b)
    m = math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b)
    s = math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b)
    L = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s
    a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s
    bb = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s
    return L, math.hypot(a, bb), math.atan2(bb, a)
def to_linear(L, C, h):
    a, b = C * math.cos(h), C * math.sin(h)
    l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3
    m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3
    s = (L - 0.0894841775 * a - 1.2914855480 * b) ** 3
    return (4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
            -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
            -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s)
def to_rgb(L, C, h):
    """OKLCH to 8-bit sRGB; chroma is cut in 1% steps until the colour is in gamut."""
    L = min(1.0, max(0.0, L))
    for k in range(101):
        rgb = to_linear(L, C * (100 - k) / 100, h)
        if all(-0.0005 <= v <= 1.0005 for v in rgb): break
    return tuple(int(math.floor(unlin(min(1.0, max(0.0, v))) * 255 + 0.5)) for v in rgb)
def luminance(rgb):
    r, g, b = (lin(c) for c in rgb)
    return 0.2126 * r + 0.7152 * g + 0.0722 * b
def contrast(x, y):
    a, b = luminance(x), luminance(y)
    if a < b: a, b = b, a
    return (a + 0.05) / (b + 0.05)
def ensure(L, C, h, against, target, direction, inks=None, rows=()):
    """Move lightness in steps of 0.002 until the 8-bit colour reaches the target on every
    background and 4.5 on every one of `rows` and, when inks are given, until one of them reaches
    4.5 on it."""
    for i in range(501):
        rgb = to_rgb(L + direction * 0.002 * i, C, h)
        if all(contrast(rgb, bg) >= target for bg in against) and all(
                contrast(rgb, bg) >= 4.5 for bg in rows) and (
                inks is None or any(contrast(ink, rgb) >= 4.5 for ink in inks)):
            return rgb
    return rgb
def hexs(rgb, alpha=None):
    s = '#%02x%02x%02x' % rgb
    return s if alpha is None else s + '%02x' % int(math.floor(alpha * 255 + 0.5))
def _build(*args):
    """`_derive`, remembered: the generator asks for the same palettes once per output."""
    return dict(_cached(*args))


@functools.lru_cache(maxsize=4096)
def _cached(*args):
    return _derive(*args)


def _derive(mode, base, accent, tint, shade, accent_range, frame=(), high=False, on_rows=False):
    """Every role. `base` gives the hue and strength of the greys, `accent` the accent, `shade` the
    ladder of `colour.shades` that replaces the mode's own lightnesses, `frame` one or two colours for what shows between the
    islands (none: the ground), `high` the high-contrast targets, `on_rows` that textSecondary also
    reads on tinted message rows (themes and custom looks)."""
    p = {**PARAMS['modes'][mode], **PARAMS['shades'][mode][shade]}
    direction = 1 if mode == 'dark' else -1
    _, Cb, h = to_oklch(parse(base))
    La, Ca, ha = to_oklch(parse(accent))
    scale = min(1.0, Cb / PARAMS['chromaReference'])
    def neutral(name, tinted):
        L, C = p[name]
        return L, C * scale * (tinted if tinted else 1.0), h
    out = {}
    for name in ('ground', 'surface', 'fill', 'hairline'):
        out[name] = to_rgb(*neutral(name, tint))
    surfaces = [out['ground'], out['surface'], out['fill']]
    frames = [out['ground']]
    if frame:
        lo, hi = PARAMS['theme']['frameL'][mode]
        frames = [to_rgb(min(hi, max(lo, L)), C, hh) for L, C, hh in (to_oklch(parse(c)) for c in frame)]
    out['frame'], out['frameEnd'] = frames[0], frames[-1]
    # Only islands sit on the frame, so it promises text and the focus ring, nothing else.
    everywhere = surfaces + [out['frame'], out['frameEnd']]
    body, big = (7.0, 4.5) if high else (4.5, 3.0)
    if high:
        out['hairline'] = ensure(*neutral('hairline', 0), surfaces, 3.0, direction)
    out['edge'] = out['hairline'] if high else out['surface']
    out['text'] = ensure(*neutral('text', 0), everywhere, body, direction)
    out['textDim'] = ensure(*neutral('textDim', 0), surfaces[:2], body, direction)
    lo, hi = accent_range
    La = min(hi, max(lo, La))
    ink = to_rgb(PARAMS['ink'][0], PARAMS['ink'][1] * scale, h)
    paper = to_rgb(PARAMS['paper'][0], PARAMS['paper'][1] * scale, h)
    out['accent'] = ensure(La, Ca, ha, surfaces[:2], big, direction, (ink, paper))
    rows = [mix(out['accent'], out['surface'], a) for a in ROW_TINTS.values()] if on_rows else []
    out['textSecondary'] = ensure(*neutral('textSecondary', 0), surfaces, body, direction, rows=rows)
    out['focus'] = ensure(La, Ca, ha, everywhere, 3.0, direction)
    out['accentText'] = ensure(La, Ca, ha, surfaces, max(body, PARAMS['accentTextContrast']), direction)
    def on(bg): return ink if contrast(ink, bg) >= contrast(paper, bg) else paper
    out['onAccent'] = on(out['accent'])
    for name in ('positive', 'warning', 'danger'):
        Ls, Cs, hs = to_oklch(parse(PARAMS['status'][name]))
        out[name] = ensure(Ls, Cs, hs, surfaces, body, direction, (ink, paper))
    out['onDanger'] = on(out['danger'])
    out['onPositive'] = on(out['positive'])
    res = {k: hexs(v) for k, v in out.items()}
    L, C, a = p['scrim']
    res['scrim'] = hexs(to_rgb(L, C * scale, h), a)
    return res


def derive(base, mode, intensity):
    """Today's palette of one colour, for a person with no accent of their own: accent = base, the
    mode's own lightnesses and its narrow accent range (`colour.modes.<mode>.accentL`)."""
    return _build(mode, base, base, PARAMS['intensity'][intensity], 'normal',
                  tuple(PARAMS['modes'][mode]['accentL']))


def accent_moved(picked, drawn):
    """'lighter' or 'darker' when `drawn` differs visibly from `picked` (`colour.accentMovedL` in
    OKLab lightness), else None."""
    delta = to_oklch(parse(drawn))[0] - to_oklch(parse(picked))[0]
    if abs(delta) < PARAMS['accentMovedL']:
        return None
    return 'lighter' if delta > 0 else 'darker'


def derive_custom(base, accent, mode, tint, shade='normal'):
    """A person's custom look for one mode as `(palette, accent_moved)`: the themes' accent range,
    any shade of the mode (another draws as normal) and any tint, clamped to `colour.customTint`."""
    if shade not in PARAMS['shades'][mode]:
        shade = 'normal'
    lo, hi = PARAMS['customTint']
    # A missing or NaN tint is the low end (`max` keeps its first argument against NaN).
    tint = lo if tint is None else min(hi, max(lo, tint))
    palette = _build(mode, base, accent, tint, shade,
                     tuple(PARAMS['theme']['accentL'][mode]), (), False, True)
    return palette, accent_moved(accent, palette['accent'])


def derive_theme(theme):
    """The palette of one recipe of `design/themes.json`."""
    mode = theme['mode']
    return _build(mode, theme['base'], theme['accent'], theme['tint'],
                  theme.get('shade', 'normal'), tuple(PARAMS['theme']['accentL'][mode]),
                  tuple(theme.get('frame', ())), theme.get('contrast') == 'high', True)


# A frame gradient is blended in plain sRGB and checked at this many steps.
FRAME_STEPS = 32
# How strongly the kits mix the accent into the surface on a mentioned and a highlighted row.
ROW_TINTS = {'mention': 0.08, 'highlight': 0.16}


def mix(over, under, alpha):
    return tuple(int(u + (o - u) * alpha + 0.5) for o, u in zip(over, under))


def promises(palette, high=False):
    """Every contrast promise of a palette as `(what, ratio, needed)`, the worst over its
    backgrounds and the whole frame gradient."""
    c = {k: parse(v[:7]) for k, v in palette.items()}
    frames = [mix(c['frameEnd'], c['frame'], i / FRAME_STEPS) for i in range(FRAME_STEPS + 1)]
    S = [c['ground'], c['surface'], c['fill']]
    body, big = (7.0, 4.5) if high else (4.5, 3.0)
    def worst(role, backgrounds): return min(contrast(c[role], bg) for bg in backgrounds)
    rows = [('text', worst('text', S + frames), body), ('textSecondary', worst('textSecondary', S), body),
            ('textDim', worst('textDim', S[:-1]), body),
            ('accentText', worst('accentText', S), max(body, PARAMS['accentTextContrast'])),
            ('accent', worst('accent', S[:-1]), big), ('onAccent', contrast(c['onAccent'], c['accent']), 4.5),
            ('focus', worst('focus', S + frames), 3.0)]
    rows += [(n, worst(n, S), body) for n in ('positive', 'warning', 'danger')]
    rows.append(('onDanger', contrast(c['onDanger'], c['danger']), 4.5))
    rows.append(('onPositive', contrast(c['onPositive'], c['positive']), 4.5))
    rows += [(f'{role} on a {name}', contrast(c[role], mix(c['accent'], c['surface'], a)), 4.5)
             for role in ('text', 'textSecondary') for name, a in ROW_TINTS.items()]
    if high:
        rows.append(('edge', worst('edge', S), 3.0))
    return rows


def _lab(colour):
    L, C, h = to_oklch(parse(colour[:7]))
    return L, C * math.cos(h), C * math.sin(h)


def _distance(a, b):
    """How different two palettes look, weighted by how much of the screen each role covers."""
    d = lambda role: math.dist(_lab(a[role]), _lab(b[role]))
    return 3 * d('surface') + d('frame') / 2 + d('frameEnd') / 2 + 0.6 * d('accent')


def older_colour(theme, palette):
    """`(base, intensity)` an app without themes should draw: the recipe's `older`, else the
    nearest of its own colours at each intensity."""
    if 'older' in theme:
        return tuple(theme['older'])
    best = None
    for base in [theme['accent'], theme['base'], *theme.get('frame', ())[:1]]:
        for intensity in PARAMS['intensity']:
            got = derive(base, theme['mode'], intensity)
            score = _distance(palette, got) + 7 * math.dist(_lab(palette['surface']), _lab(got['surface']))
            if best is None or score < best[0]:
                best = (score, base, intensity)
    return best[1], best[2]


# A person's avatar colour. The definition both clients port; design/vectors/person-colour.json is
# generated from it. `people.colours` is frozen (see design/colour.json).
FNV_OFFSET = 0x811C9DC5
FNV_PRIME = 0x01000193


def fnv1a32(data: bytes) -> int:
    """32-bit FNV-1a: XOR each byte in, then multiply by the prime, modulo 2**32."""
    h = FNV_OFFSET
    for b in data:
        h = ((h ^ b) * FNV_PRIME) & 0xFFFFFFFF
    return h


def person_colour(user_id):
    """`people.colours[fnv1a32(utf8(id)) mod len]`, the id used exactly as given; None for a missing
    or empty id (the avatar keeps the neutral fill)."""
    if not user_id:
        return None
    colours = PARAMS['people']['colours']
    return colours[fnv1a32(user_id.encode('utf-8')) % len(colours)]


# A community role's name colour. The role stores the hex its admin chose, which is never drawn as is:
# `role_colour` moves its lightness until it reads on the viewer's own theme.
# design/vectors/role-colour.json is generated from it.
ROLE_SURFACES = ('ground', 'surface', 'fill')


def role_colour(colour, palette, mode):
    """`colour` (`#rrggbb`, either case) as `#rrggbb` with at least 4.5:1 on the ground, surface and
    fill of `palette` (a `derive` result), lighter in dark mode and darker in light mode, keeping
    hue. None for anything else: the caller uses `text`. For text and dots only, never a background."""
    direction = {'dark': 1, 'light': -1}[mode]
    if not isinstance(colour, str) or not re.fullmatch(r'#[0-9a-fA-F]{6}', colour):
        return None
    surfaces = [parse(palette[name]) for name in ROLE_SURFACES]
    return hexs(ensure(*to_oklch(parse(colour)), surfaces, 4.5, direction))
