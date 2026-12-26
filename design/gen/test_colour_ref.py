"""Tests for `design/gen/colour_ref.py`, run with the Python standard library only.

`colour_ref.py` is the definition of the palette algorithm: the TypeScript and
Rust ports must reproduce the vectors generated from it, so these tests pin the
reference itself before any port exists.

    python3 -m unittest discover -s design/gen -p 'test_*.py' -v
"""

from __future__ import annotations

import colorsys
import json
import pathlib
import random
import sys
import unittest
from typing import Iterator

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import colour_ref as ref  # noqa: E402  (after the path fix above)
import gen_tokens as gen  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]

# The approved mock-up palette for #8E75FF, dark mode, minimal intensity.
DEFAULT = {
    "ground": "#121214",
    "surface": "#1b1b1f",
    "fill": "#26262c",
    "hairline": "#3a3a44",
    "text": "#f2f2f5",
    "textSecondary": "#a9a9b4",
    "textDim": "#8a8a96",
    "accent": "#8e75ff",
    "onAccent": "#121214",
    "accentText": "#afa5fe",
    "focus": "#8e75ff",
    "positive": "#3ddc84",
    "warning": "#ffb84d",
    "danger": "#ff6b7d",
    "onDanger": "#121214",
    "onPositive": "#121214",
    "scrim": "#09081199",
    "frame": "#121214",
    "frameEnd": "#121214",
    "edge": "#1b1b1f",
}

# A copy of `gen_tokens.VECTOR_BASES`: this module pins the reference and must
# stay importable before the generator learns the colour renderers.
VECTOR_BASES = [
    "#8E75FF",
    "#0d9488",
    "#3b82f6",
    "#ef4444",
    "#f59e0b",
    "#22c55e",
    "#ec4899",
    "#8a5ce6",
    "#0a6638",
    "#000000",
    "#ffffff",
    "#808080",
    "#ff0000",
    "#ffff00",
    "#00ff00",
    "#0000ff",
]

MODES = ("dark", "light")
INTENSITIES = ("minimal", "balanced", "vibrant")


def _hex(rgb: tuple[float, float, float]) -> str:
    """An HSV triple from `colorsys` as `#rrggbb`, converted with `round()`."""
    channels = (int(round(value * 255)) for value in rgb)
    return "#%02x%02x%02x" % tuple(channels)


def sweep_bases() -> list[str]:
    """The vector bases plus a hue circle at four (saturation, value) levels."""
    bases = list(VECTOR_BASES)
    for hue in range(0, 360, 10):
        for saturation, value in ((1, 1), (0.6, 0.9), (0.9, 0.4), (0.2, 0.95)):
            bases.append(_hex(colorsys.hsv_to_rgb(hue / 360, saturation, value)))
    return bases


class DefaultPaletteTest(unittest.TestCase):
    def test_default_palette_is_the_mock_up(self):
        # Dict equality, any key order.
        self.assertEqual(ref.derive("#8E75FF", "dark", "minimal"), DEFAULT)

    def test_roles_are_complete(self):
        self.assertEqual(sorted(ref.derive("#808080", "light", "vibrant")), sorted(ref.ROLES))

    def test_hex_case_does_not_matter(self):
        self.assertEqual(
            ref.derive("#8e75ff", "dark", "minimal"), ref.derive("#8E75FF", "dark", "minimal")
        )

    def test_bad_base_rejected(self):
        for bad in ("", "#fff", "red", "#8E75FF00", "8E75FF"):
            with self.subTest(base=bad):
                with self.assertRaises(ValueError):
                    ref.derive(bad, "dark", "minimal")


class ContrastRulesTest(unittest.TestCase):
    def test_contrast_rules_hold_across_a_sweep(self):
        for base in sweep_bases():
            for mode in MODES:
                for intensity in INTENSITIES:
                    palette = ref.derive(base, mode, intensity)

                    def ratio(role: str, background: str) -> float:
                        return ref.contrast(
                            ref.parse(palette[role]), ref.parse(palette[background])
                        )

                    def check(role: str, background: str, target: float) -> None:
                        got = ratio(role, background)
                        message = (
                            f"{base} {mode} {intensity}: {role} {palette[role]} on "
                            f"{background} {palette[background]} is {got:.3f}:1, "
                            f"need {target}:1"
                        )
                        self.assertGreaterEqual(got, target, message)

                    for role in (
                        "text",
                        "textSecondary",
                        "accentText",
                        "positive",
                        "warning",
                        "danger",
                    ):
                        for background in ("ground", "surface", "fill"):
                            check(role, background, 4.5)
                    for background in ("ground", "surface"):
                        check("textDim", background, 4.5)
                        check("accent", background, 3.0)
                    for background in ("ground", "surface", "fill"):
                        check("accentText", background, ref.PARAMS["accentTextContrast"])
                        check("focus", background, 3.0)
                    check("onAccent", "accent", 4.5)
                    check("onDanger", "danger", 4.5)
                    check("onPositive", "positive", 4.5)



class PersonColourTest(unittest.TestCase):
    def test_fnv1a32_published_values(self):
        self.assertEqual(ref.fnv1a32(b""), 0x811C9DC5)
        self.assertEqual(ref.fnv1a32(b"a"), 0xE40C292C)
        self.assertEqual(ref.fnv1a32(b"foobar"), 0xBF9CF968)

    def test_missing_or_empty_id_has_no_colour(self):
        self.assertIsNone(ref.person_colour(""))
        self.assertIsNone(ref.person_colour(None))

    def test_hashes_utf8_bytes(self):
        colours = ref.PARAMS["people"]["colours"]
        self.assertEqual(ref.person_colour("zoë"), colours[ref.fnv1a32("zoë".encode("utf-8")) % 9])

    def test_every_colour_reads_with_dark_ink_in_both_modes(self):
        # The avatar's inks are the palette's ground and text; the darker of the two must reach 4.5
        # on every person colour unchanged, in dark and in light, so the kit never nudges them.
        for colour in ref.PARAMS["people"]["colours"]:
            for mode in ("dark", "light"):
                palette = ref.derive("#8E75FF", mode, "minimal")
                inks = [ref.parse(palette["ground"]), ref.parse(palette["text"])]
                darker = min(inks, key=ref.luminance)
                with self.subTest(colour=colour, mode=mode):
                    self.assertGreaterEqual(ref.contrast(darker, ref.parse(colour)), 4.5)


def _mixed(over: str, under: str, alpha: float) -> tuple:
    """`over` blended into `under` per 8-bit channel, as the kits tint a message row."""
    pairs = zip(ref.parse(over), ref.parse(under))
    return tuple(int(o * alpha + u * (1 - alpha) + 0.5) for o, u in pairs)


class RoleColourTest(unittest.TestCase):
    def test_bad_input_gives_nothing(self):
        palette = ref.derive("#8E75FF", "dark", "minimal")
        for bad in (None, "", "#fff", "red", "#12345g", "#8E75FF00", "8E75FF"):
            with self.subTest(colour=bad):
                self.assertIsNone(ref.role_colour(bad, palette, "dark"))

    def test_a_readable_colour_is_unchanged(self):
        palette = ref.derive("#8E75FF", "dark", "minimal")
        self.assertEqual(ref.role_colour("#FFFF00", palette, "dark"), "#ffff00")

    def test_every_vector_reads_on_every_surface(self):
        for row in gen.role_vectors({"colour": ref.PARAMS}):
            palette = ref.derive(row["base"], row["mode"], row["intensity"])
            for stored, drawn in row["colours"].items():
                for under in ref.ROLE_SURFACES:
                    with self.subTest(row=(row["base"], row["mode"]), stored=stored, under=under):
                        got = ref.contrast(ref.parse(drawn), ref.parse(palette[under]))
                        self.assertGreaterEqual(got, 4.5)

    def test_tinted_message_rows_fall_under_4_5(self):
        # The measurement the guide records: a mentioned row mixes accent in at `state.pressed`, a
        # highlighted one at `state.hoverOnFill`. Under 4.5 means those rows draw the name in `text`.
        state = json.loads((ROOT / "design" / "tokens.json").read_text(encoding="utf-8"))["state"]
        worst = {"pressed": 21.0, "hoverOnFill": 21.0}
        for row in gen.role_vectors({"colour": ref.PARAMS}):
            palette = ref.derive(row["base"], row["mode"], row["intensity"])
            for drawn in row["colours"].values():
                for under in ref.ROLE_SURFACES:
                    for name in worst:
                        tint = _mixed(palette["accent"], palette[under], state[name])
                        worst[name] = min(worst[name], ref.contrast(ref.parse(drawn), tint))
        self.assertEqual({k: round(v, 2) for k, v in worst.items()}, {"pressed": 3.8, "hoverOnFill": 3.18})

    def test_hovered_rows_dip_and_text_reads_on_every_tint(self):
        # The guide's other two figures: a hovered row mixes `text` in at `state.hover` and keeps the
        # role colour; `text`, which the accent tints fall back to, stays readable on all of them.
        state = json.loads((ROOT / "design" / "tokens.json").read_text(encoding="utf-8"))["state"]
        hovered, text = 21.0, 21.0
        for row in gen.role_vectors({"colour": ref.PARAMS}):
            palette = ref.derive(row["base"], row["mode"], row["intensity"])
            ink = ref.parse(palette["text"])
            for under in ref.ROLE_SURFACES:
                tint = _mixed(palette["text"], palette[under], state["hover"])
                text = min(text, ref.contrast(ink, tint))
                for name in ("pressed", "hoverOnFill"):
                    text = min(text, ref.contrast(ink, _mixed(palette["accent"], palette[under], state[name])))
                for drawn in row["colours"].values():
                    hovered = min(hovered, ref.contrast(ref.parse(drawn), tint))
        self.assertEqual(round(hovered, 2), 4.04)
        self.assertGreaterEqual(text, 4.5)

THEMES = json.loads((ROOT / "design" / "themes.json").read_text(encoding="utf-8"))["themes"]
# Frozen: a stored id must keep naming a theme. Add to this list; never change or remove one.
THEME_IDS = """midnight blue-hour lights-out glow-stick ember cherry-cola espresso pine deep-sea
northern-lights last-call arcade graphite thunder old-penny swamp grape-soda chalkboard fresh-paint
newsprint fire-truck lemonade taxi mint-chip matcha peach bubblegum beach-day sherbet pool-party
cloudy lilac permanent-marker""".split()


def broken(palette: dict, high: bool = False) -> list:
    return [row for row in ref.promises(palette, high) if row[1] < row[2]]


class ThemeTest(unittest.TestCase):
    def test_ids_are_unique_and_none_is_lost(self):
        ids = [theme["id"] for theme in THEMES]
        self.assertEqual(len(ids), len(set(ids)))
        self.assertEqual(ids, THEME_IDS)

    def test_every_theme_keeps_every_promise(self):
        for theme in THEMES:
            with self.subTest(theme=theme["id"]):
                palette = ref.derive_theme(theme)
                self.assertEqual(sorted(palette), sorted(ref.ROLES))
                self.assertEqual(broken(palette, theme.get("contrast") == "high"), [])

    def test_the_check_looks_inside_the_gradient(self):
        # Grey text reads on a black end and on a white end, and not half way between.
        palette = {**ref.derive("#808080", "dark", "minimal"), "ground": "#000000",
                   "surface": "#000000", "fill": "#000000", "text": "#767676",
                   "frame": "#000000", "frameEnd": "#ffffff"}
        ends = [ref.contrast(ref.parse("#767676"), ref.parse(end)) for end in ("#000000", "#ffffff")]
        self.assertGreaterEqual(min(ends), 4.5)
        self.assertIn("text", [row[0] for row in broken(palette)])

    def test_an_older_app_gets_the_recipe_colour_or_the_nearest(self):
        by_id = {theme["id"]: theme for theme in THEMES}
        for name, want in (("taxi", ("#f5b800", "vibrant")), ("midnight", ("#1d4ed8", "vibrant"))):
            self.assertEqual(ref.older_colour(by_id[name], ref.derive_theme(by_id[name])), want)


# A custom look has no frame. A framed theme's focus ring also has to read on its frame, so the
# theme draws it further from the background than the copy does. No other role may differ.
FRAME_ONLY = ("frame", "frameEnd", "edge")
FOCUS_MOVED_BY_THE_FRAME = {"deep-sea", "arcade", "fire-truck", "beach-day", "sherbet",
                            "pool-party"}
# These recipes pick an accent that does not reach 3:1 on their own islands: the theme itself draws
# it darker, so the copied look says so too.
ACCENT_MOVED_BY_THE_THEME = {"peach": "darker", "pool-party": "darker"}


def random_looks(count: int) -> Iterator[tuple]:
    """Seeded: base, accent, mode, a tint in and around the range, and any shade of the mode."""
    rng = random.Random(20261225)
    for _ in range(count):
        mode = rng.choice(MODES)
        yield ("#%06x" % rng.getrandbits(24), "#%06x" % rng.getrandbits(24), mode,
               rng.uniform(0, 7), rng.choice(list(ref.PARAMS["shades"][mode])))


class CustomColourTest(unittest.TestCase):
    def test_any_look_keeps_every_promise(self):
        for case in random_looks(3000):
            palette, moved = ref.derive_custom(*case)
            with self.subTest(case=case):
                self.assertEqual(broken(palette), [])
                self.assertEqual(moved, ref.accent_moved(case[1], palette["accent"]))

    def test_the_look_copied_from_a_theme_is_the_theme(self):
        for theme in THEMES:
            if theme.get("contrast") == "high":
                continue
            with self.subTest(theme=theme["id"]):
                want = ref.derive_theme(theme)
                got, moved = ref.derive_custom(theme["base"], theme["accent"], theme["mode"],
                                               theme["tint"], theme.get("shade", "normal"))
                differs = tuple(role for role in ref.ROLES
                                if role not in FRAME_ONLY and got[role] != want[role])
                self.assertEqual(differs,
                                 ("focus",) if theme["id"] in FOCUS_MOVED_BY_THE_FRAME else ())
                self.assertEqual(moved, ACCENT_MOVED_BY_THE_THEME.get(theme["id"]))

    def test_a_look_without_its_own_accent_is_not_a_custom_look(self):
        # Today's palette keeps today's narrow accent range; a custom look has the themes' one.
        self.assertNotEqual(ref.derive_custom("#000080", "#000080", "light", 2.5)[0],
                            ref.derive("#000080", "light", "balanced"))

    def test_the_tint_is_clamped(self):
        for given, used in ((0, 1), (-3, 1), (9, 6)):
            self.assertEqual(ref.derive_custom("#3b82f6", "#ffb547", "dark", given),
                             ref.derive_custom("#3b82f6", "#ffb547", "dark", used))
        self.assertNotEqual(ref.derive_custom("#3b82f6", "#ffb547", "dark", 2.5),
                            ref.derive_custom("#3b82f6", "#ffb547", "dark", 3.3))

    def test_a_non_finite_or_missing_tint_is_an_end_of_the_range(self):
        look = lambda tint: ref.derive_custom("#3b82f6", "#ffb547", "dark", tint)
        for tint in (float("nan"), float("-inf"), None):
            with self.subTest(tint=tint):
                self.assertEqual(look(tint), look(1))
        self.assertEqual(look(float("inf")), look(6))

    def test_small_text_reads_on_tinted_rows_and_stays_weaker(self):
        # A look that drew textSecondary at 3.79 on a highlighted row.
        palette, _ = ref.derive_custom("#69bcac", "#a1fefe", "dark", 4.72, "rich")
        self.assertEqual(broken(palette), [])
        surface = ref.parse(palette["surface"])
        self.assertLess(ref.contrast(ref.parse(palette["textSecondary"]), surface),
                        ref.contrast(ref.parse(palette["text"]), surface))

    def test_a_shade_of_the_other_mode_draws_as_normal(self):
        self.assertEqual(ref.derive_custom("#3b82f6", "#ffb547", "light", 2.5, "deep"),
                         ref.derive_custom("#3b82f6", "#ffb547", "light", 2.5))
        self.assertNotEqual(ref.derive_custom("#3b82f6", "#ffb547", "dark", 2.5, "deep"),
                            ref.derive_custom("#3b82f6", "#ffb547", "dark", 2.5))

    def test_the_accent_says_which_way_it_moved(self):
        moved = lambda accent, mode: ref.derive_custom("#000000", accent, mode, 1)[1]
        self.assertEqual(moved("#000000", "dark"), "lighter")
        self.assertEqual(moved("#ffffff", "light"), "darker")
        self.assertIsNone(moved("#8E75FF", "dark"))


if __name__ == "__main__":
    unittest.main()
