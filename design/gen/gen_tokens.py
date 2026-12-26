#!/usr/bin/env python3
"""Generate the design token outputs from `design/tokens.json`, `design/colour.json`,
`design/themes.json` and the behaviour patterns in `design/behaviour/`.

`design/tokens.json` is the single source of truth for spacing, radii,
control sizes, fonts, text styles, shadows, motion, breakpoints, layout, icon, avatar
sizes, border widths and state alphas; `design/colour.json` holds the
parameters of the palette derivation and `design/themes.json` the named themes. This program validates both and renders
every registered output. Generated files are never edited by hand: fix the
source or the renderer and re-run

    python3 design/gen/gen_tokens.py

Only the Python standard library is used, so the staleness check needs no
install step.
"""

from __future__ import annotations

import json
import math
import re
import sys
from pathlib import Path
from types import ModuleType
from typing import Callable, NoReturn

# `colour_ref` lives beside this script, and the tests import from that folder too.
# It is imported inside `colour_vectors`, not here: importing it parses
# `design/colour.json`, so a broken parameter file has to reach `main` as one
# `error:` line instead of a traceback at module load.
sys.path.insert(0, str(Path(__file__).resolve().parent))

# `gen_error` lives beside this script too; `gen_icons` raises the same class.
from gen_error import TokenError  # noqa: E402  (after the path fix above)

# The role names and the order every renderer emits them in. A copy of
# `colour_ref.ROLES`, which cannot be imported above; the tests pin them equal.
ROLES = [
    "ground",
    "surface",
    "fill",
    "hairline",
    "text",
    "textSecondary",
    "textDim",
    "accent",
    "onAccent",
    "accentText",
    "focus",
    "positive",
    "warning",
    "danger",
    "onDanger",
    "onPositive",
    "scrim",
    "frame",
    "frameEnd",
    "edge",
]

ROOT = Path(__file__).resolve().parents[2]
# Relative to the repo root, so `run` can read it below any checkout.
SOURCE = Path("design") / "tokens.json"
COLOUR_SOURCE = Path("design") / "colour.json"
THEMES_SOURCE = Path("design") / "themes.json"

# Source order is the order the renderers emit.
GROUPS = (
    "space",
    "radius",
    "control",
    "font",
    "text",
    "shadow",
    "motion",
    "breakpoint",
    "layout",
    "icon",
    "avatar",
    "border",
    "state",
    "density",
)
SCALAR_GROUPS = (
    "space",
    "radius",
    "control",
    "motion",
    "breakpoint",
    "layout",
    "icon",
    "avatar",
    "border",
    "state",
)
TEXT_FIELDS = ("font", "size", "line", "weight")
SHADOW_FIELDS = ("x", "y", "blur", "alpha", "alphaLight")
WEIGHTS = (400, 500, 600, 700)
# Motion is written to Rust as `u32` milliseconds.
MOTION_MAX = 2**32 - 1
# A density is a second value set for some of the same token names, for one kind of
# input: `density.touch` is what a touch-first client (Android) uses in place of the
# pointer values. `control` repeats the `control` group's keys exactly.
DENSITY_FIELDS = ("control", "listRow", "hitArea")
DENSITY_LIST_ROW = ("md", "lg")
KEY = re.compile(r"[a-z0-9][A-Za-z0-9]*")

# `design/colour.json`: the derivation parameters. `ROLES` order is the order
# every renderer emits the palette in.
COLOUR_FIELDS = (
    "chromaReference",
    "intensity",
    "accentTextContrast",
    "ink",
    "paper",
    "status",
    "people",
    "code",
    "modes",
    "shades",
    "customTint",
    "theme",
    "accentMovedL",
)
# The roles a shade may replace: all of them, except `normal`, which replaces none.
SHADE_ROLES = ("ground", "surface", "fill", "hairline")
CHROMA_TINT_MAX = 100.0
THEME_REQUIRED = ("id", "name", "mode", "base", "accent", "tint", "line")
THEME_OPTIONAL = ("shade", "frame", "contrast", "older")
# A stored theme name: what the server accepts.
THEME_ID = re.compile(r"[a-z][a-z0-9-]{0,31}")
COLOUR_INTENSITIES = ("minimal", "balanced", "vibrant")
COLOUR_STATUS = ("positive", "warning", "danger")
COLOUR_MODES = ("dark", "light")
COLOUR_MODE_ROLES = (
    "ground",
    "surface",
    "fill",
    "hairline",
    "text",
    "textSecondary",
    "textDim",
)
COLOUR_MODE_FIELDS = COLOUR_MODE_ROLES + ("accentL", "scrim")
COLOUR_HEX = re.compile(r"#[0-9a-fA-F]{6}")
# `colour.people`: the avatar colours of people. Frozen: a person's colour is picked by
# `fnv1a32(id) mod len`, so any change to this list re-colours everyone in both clients.
PEOPLE_FIELDS = ("frozen", "colours")
# `colour.code`: the two colours of a QrCode. Fixed at black on white so a camera can read it.
CODE_FIELDS = ("frozen", "ink", "paper")
FIXED_CODE = {"ink": "#000000", "paper": "#FFFFFF"}
FROZEN_PEOPLE = (
    "#FF8FB8",
    "#FFA366",
    "#E0C060",
    "#A6D36A",
    "#5FD49A",
    "#5ED1D1",
    "#6FB1F5",
    "#9AA0FF",
    "#C792F0",
)
# OKLab lightness and chroma bounds for a `[L, C]` pair.
LIGHTNESS_MAX = 1
CHROMA_MAX = 0.4

USAGE = "usage: gen_tokens.py [--check]"

# Output path relative to the repo root -> renderer taking the loaded source
# documents (`{"tokens": ..., "colour": ..., "themes": ..., "icons": ...}`).
# The TypeScript, Rust and Kotlin renderers register themselves here; `run`
# merges in the icon set's outputs, whose paths depend on the loaded icons.
OUTPUTS: dict[Path, Callable[[dict], str]] = {}


def _icons_module() -> ModuleType:
    """The icon renderer, imported when `run` needs it rather than at module load."""
    import gen_icons

    return gen_icons


def _fail(path: str, message: str) -> NoReturn:
    raise TokenError(f"{path}: {message}")


def _mapping(path: str, value: object) -> dict:
    if not isinstance(value, dict):
        _fail(path, f"expected an object, got {value!r}")
    return value


def _key(path: str, key: object) -> None:
    if not isinstance(key, str) or not KEY.fullmatch(key):
        _fail(path, f"expected a name matching [a-z0-9][A-Za-z0-9]*, got {key!r}")


def _number(
    path: str,
    value: object,
    *,
    signed: bool = False,
    maximum: float | None = None,
    integer: bool = False,
) -> None:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        _fail(path, f"expected a number, got {value!r}")
    if not math.isfinite(value):
        _fail(path, f"expected a finite number, got {value!r}")
    # An int is whole by definition; only a float can carry a fraction.
    if integer and isinstance(value, float) and not value.is_integer():
        _fail(path, f"expected a whole number, got {value!r}")
    if not signed and value < 0:
        _fail(path, f"expected a non-negative number, got {value!r}")
    if maximum is not None and value > maximum:
        _fail(path, f"expected a number from 0 to {fmt_num(maximum)}, got {value!r}")


def _positive(path: str, value: object) -> None:
    _number(path, value)
    if value == 0:
        _fail(path, f"expected a positive number, got {value!r}")


def _hex_colour(path: str, value: object) -> None:
    if not isinstance(value, str) or not COLOUR_HEX.fullmatch(value):
        _fail(path, f"expected #rrggbb, got {value!r}")


def _numbers(path: str, value: object, maxima: tuple[float, ...]) -> None:
    """A fixed-length list of numbers, each from 0 to its maximum."""
    if not isinstance(value, list) or len(value) != len(maxima):
        _fail(path, f"expected a list of {len(maxima)} numbers, got {value!r}")
    for index, (item, maximum) in enumerate(zip(value, maxima)):
        _number(f"{path}[{index}]", item, maximum=maximum)


def _exact(path: str, value: object, expected: tuple[str, ...]) -> dict:
    """A mapping with exactly `expected` as its keys; name the key that is wrong."""
    value = _mapping(path, value)
    for key in value:
        if key not in expected:
            _fail(f"{path}.{key}", "unknown entry")
    for key in expected:
        if key not in value:
            _fail(f"{path}.{key}", "missing")
    return value


def _colour_mode(path: str, mode: object) -> None:
    mode = _exact(path, mode, COLOUR_MODE_FIELDS)
    for role in COLOUR_MODE_ROLES:
        _numbers(f"{path}.{role}", mode[role], (LIGHTNESS_MAX, CHROMA_MAX))
    accent = mode["accentL"]
    _numbers(f"{path}.accentL", accent, (LIGHTNESS_MAX, LIGHTNESS_MAX))
    if accent[0] >= accent[1]:
        _fail(f"{path}.accentL", f"expected lo < hi, got {accent!r}")
    _numbers(f"{path}.scrim", mode["scrim"], (LIGHTNESS_MAX, CHROMA_MAX, 1))


def validate_colour(data: object) -> dict:
    """Check the parsed colour parameters against the schema and return them unchanged."""
    data = _exact("colour", data, COLOUR_FIELDS)
    _positive("colour.chromaReference", data["chromaReference"])
    _positive("colour.accentTextContrast", data["accentTextContrast"])
    _numbers("colour.ink", data["ink"], (LIGHTNESS_MAX, CHROMA_MAX))
    _numbers("colour.paper", data["paper"], (LIGHTNESS_MAX, CHROMA_MAX))
    intensity = _exact("colour.intensity", data["intensity"], COLOUR_INTENSITIES)
    for name in COLOUR_INTENSITIES:
        _positive(f"colour.intensity.{name}", intensity[name])
    status = _exact("colour.status", data["status"], COLOUR_STATUS)
    for name in COLOUR_STATUS:
        _hex_colour(f"colour.status.{name}", status[name])
    people = _exact("colour.people", data["people"], PEOPLE_FIELDS)
    if not isinstance(people["frozen"], str) or not people["frozen"].strip():
        _fail("colour.people.frozen", "expected the note that the list is frozen")
    colours = people["colours"]
    if not isinstance(colours, list):
        _fail("colour.people.colours", f"expected a list, got {colours!r}")
    for index, value in enumerate(colours):
        _hex_colour(f"colour.people.colours[{index}]", value)
    if tuple(colours) != FROZEN_PEOPLE:
        _fail(
            "colour.people.colours",
            "the list is frozen: changing, adding, removing or reordering a colour re-colours "
            "every person (see design/guide/tokens-and-colour.md)",
        )
    code = _exact("colour.code", data["code"], CODE_FIELDS)
    if not isinstance(code["frozen"], str) or not code["frozen"].strip():
        _fail("colour.code.frozen", "expected the note on why the colours are fixed")
    for name, fixed in FIXED_CODE.items():
        if code[name] != fixed:
            _fail(f"colour.code.{name}", f"a scannable code is always black on white, expected {fixed}")
    modes = _exact("colour.modes", data["modes"], COLOUR_MODES)
    for name in COLOUR_MODES:
        _colour_mode(f"colour.modes.{name}", modes[name])
    _shades(data)
    _numbers("colour.customTint", data["customTint"], (CHROMA_TINT_MAX, CHROMA_TINT_MAX))
    if data["customTint"][0] >= data["customTint"][1]:
        _fail("colour.customTint", f"expected lo < hi, got {data['customTint']!r}")
    theme = _exact("colour.theme", data["theme"], ("accentL", "frameL"))
    for name in ("accentL", "frameL"):
        ranges = _exact(f"colour.theme.{name}", theme[name], COLOUR_MODES)
        for mode in COLOUR_MODES:
            path = f"colour.theme.{name}.{mode}"
            _numbers(path, ranges[mode], (LIGHTNESS_MAX, LIGHTNESS_MAX))
            if ranges[mode][0] >= ranges[mode][1]:
                _fail(path, f"expected lo < hi, got {ranges[mode]!r}")
    _positive("colour.accentMovedL", data["accentMovedL"])
    return data


def _shades(data: dict) -> None:
    shades = _exact("colour.shades", data["shades"], COLOUR_MODES)
    for mode in COLOUR_MODES:
        ladders = _mapping(f"colour.shades.{mode}", shades[mode])
        if ladders.get("normal") != {}:
            _fail(f"colour.shades.{mode}.normal", "expected {}, the mode's own lightnesses")
        for name, ladder in ladders.items():
            path = f"colour.shades.{mode}.{name}"
            _key(path, name)
            if name == "normal":
                continue
            ladder = _exact(path, ladder, SHADE_ROLES)
            for role in SHADE_ROLES:
                _numbers(f"{path}.{role}", ladder[role], (LIGHTNESS_MAX, CHROMA_MAX))


def validate_themes(data: object, colour: dict) -> list[dict]:
    """Check the parsed theme recipes against the schema and return the list of them."""
    themes = _exact("themes", data, ("themes",))["themes"]
    if not isinstance(themes, list) or not themes:
        _fail("themes.themes", f"expected a list of themes, got {themes!r}")
    seen: set[str] = set()
    names: set[str] = set()
    for index, theme in enumerate(themes):
        path = f"themes[{index}]"
        theme = _mapping(path, theme)
        for key in THEME_REQUIRED:
            if key not in theme:
                _fail(f"{path}.{key}", "missing")
        for key in theme:
            if key not in THEME_REQUIRED + THEME_OPTIONAL:
                _fail(f"{path}.{key}", "unknown field")
        ident = theme["id"]
        if not isinstance(ident, str) or not THEME_ID.fullmatch(ident):
            _fail(f"{path}.id", f"expected a name matching {THEME_ID.pattern}, got {ident!r}")
        if ident in seen:
            _fail(f"{path}.id", f"duplicate id {ident!r}")
        seen.add(ident)
        path = f"themes.{ident}"
        for key in ("name", "line"):
            if not isinstance(theme[key], str) or not theme[key].strip():
                _fail(f"{path}.{key}", f"expected text, got {theme[key]!r}")
        if theme["name"] in names:
            _fail(f"{path}.name", f"duplicate name {theme['name']!r}")
        names.add(theme["name"])
        mode = theme["mode"]
        if mode not in COLOUR_MODES:
            _fail(f"{path}.mode", f"expected dark or light, got {mode!r}")
        for key in ("base", "accent"):
            _hex_colour(f"{path}.{key}", theme[key])
        _positive(f"{path}.tint", theme["tint"])
        if theme.get("shade", "normal") not in colour["shades"][mode]:
            _fail(f"{path}.shade", f"unknown {mode} shade {theme['shade']!r}")
        if "frame" in theme:
            frame = theme["frame"]
            if not isinstance(frame, list) or len(frame) not in (1, 2):
                _fail(f"{path}.frame", f"expected one or two colours, got {frame!r}")
            for value in frame:
                _hex_colour(f"{path}.frame", value)
        if theme.get("contrast", "high") != "high":
            _fail(f"{path}.contrast", f"expected 'high' or nothing, got {theme['contrast']!r}")
        if "older" in theme:
            older = theme["older"]
            if not isinstance(older, list) or len(older) != 2 or older[1] not in COLOUR_INTENSITIES:
                _fail(f"{path}.older", f"expected [colour, intensity], got {older!r}")
            _hex_colour(f"{path}.older", older[0])
    return themes


def _fields(path: str, value: object, expected: tuple[str, ...]) -> dict:
    value = _mapping(path, value)
    if set(value) != set(expected):
        found = ", ".join(sorted(value)) or "nothing"
        _fail(path, f"expected exactly {', '.join(expected)}, got {found}")
    return value


def _scalar_group(name: str, group: object) -> None:
    for key, value in _mapping(name, group).items():
        path = f"{name}.{key}"
        _key(path, key)
        if name == "motion":
            _number(path, value, maximum=MOTION_MAX, integer=True)
        elif name == "state":
            # A state layer is an alpha, from clear to solid.
            _number(path, value, maximum=1)
        else:
            _number(path, value)


def _font_group(group: object) -> None:
    for key, value in _mapping("font", group).items():
        path = f"font.{key}"
        _key(path, key)
        if not isinstance(value, str) or not value.strip():
            _fail(path, f"expected a non-empty font name, got {value!r}")
        # Both renderers write the family into a string literal.
        if any(
            ch in '"\\' or ord(ch) < 0x20 or 0x7F <= ord(ch) <= 0x9F for ch in value
        ):
            _fail(
                path,
                "expected a font name without control characters, double quotes or "
                f"backslashes, got {value!r}",
            )


def _text_group(group: object, fonts: dict) -> None:
    for key, style in _mapping("text", group).items():
        path = f"text.{key}"
        _key(path, key)
        style = _fields(path, style, TEXT_FIELDS)
        font = style["font"]
        if not isinstance(font, str) or font not in fonts:
            _fail(f"{path}.font", f"unknown font {font!r}")
        for field in ("size", "line"):
            _number(f"{path}.{field}", style[field])
        weight = style["weight"]
        if isinstance(weight, bool) or weight not in WEIGHTS:
            allowed = ", ".join(str(weight) for weight in WEIGHTS)
            _fail(f"{path}.weight", f"expected one of {allowed}, got {style['weight']!r}")


def _shadow_group(group: object) -> None:
    for key, shadow in _mapping("shadow", group).items():
        path = f"shadow.{key}"
        _key(path, key)
        shadow = _fields(path, shadow, SHADOW_FIELDS)
        # A shadow may be offset in any direction; blur and alpha stay bounded.
        for field in ("x", "y"):
            _number(f"{path}.{field}", shadow[field], signed=True)
        _number(f"{path}.blur", shadow["blur"])
        _number(f"{path}.alpha", shadow["alpha"], maximum=1)
        _number(f"{path}.alphaLight", shadow["alphaLight"], maximum=1)


def _density_group(group: object, control: dict) -> None:
    for key, density in _mapping("density", group).items():
        path = f"density.{key}"
        _key(path, key)
        density = _fields(path, density, DENSITY_FIELDS)
        sizes = _exact(f"{path}.control", density["control"], tuple(control))
        for size, value in sizes.items():
            _number(f"{path}.control.{size}", value)
        rows = _exact(f"{path}.listRow", density["listRow"], DENSITY_LIST_ROW)
        for size, value in rows.items():
            _number(f"{path}.listRow.{size}", value)
        _number(f"{path}.hitArea", density["hitArea"])


def validate(data: object) -> dict:
    """Check the parsed source against the schema and return it unchanged."""
    data = _mapping("design/tokens.json", data)
    for name in data:
        if name not in GROUPS:
            _fail(str(name), "unknown group")
    for name in GROUPS:
        if name not in data:
            _fail(name, "missing group")
    for name in GROUPS:
        group = data[name]
        if name in SCALAR_GROUPS:
            _scalar_group(name, group)
        elif name == "font":
            _font_group(group)
        elif name == "text":
            _text_group(group, data["font"])
        elif name == "density":
            _density_group(group, data["control"])
        else:
            _shadow_group(group)
    return data


class _Object(dict):
    """A parsed JSON object that remembers the keys it repeated."""

    repeated: list


def _object(pairs: list[tuple[str, object]]) -> dict:
    """`object_pairs_hook`: a repeated key would silently keep only the last value."""
    result = _Object()
    result.repeated = []
    for key, value in pairs:
        if key in result:
            result.repeated.append(key)
        result[key] = value
    return result


def _reject_duplicates(value: object, path: str = "") -> None:
    """Raise for the first repeated key, naming its dotted path."""
    if not isinstance(value, _Object):
        return
    for key in value.repeated:
        _fail(f"{path}{key}", "duplicate key")
    for key, child in value.items():
        _reject_duplicates(child, f"{path}{key}.")


def _read_json(path: Path) -> object:
    """Read and parse one JSON document; a repeated key is an error."""
    try:
        text = Path(path).read_text(encoding="utf-8")
    except OSError as error:
        raise TokenError(f"{path}: cannot read: {error.strerror}") from error
    try:
        data = json.loads(text, object_pairs_hook=_object)
    except json.JSONDecodeError as error:
        raise TokenError(
            f"{path}:{error.lineno}:{error.colno}: invalid JSON: {error.msg}"
        ) from error
    _reject_duplicates(data)
    return data


def load(path: Path) -> dict:
    """Parse and validate `design/tokens.json`; raise `TokenError` when it is wrong."""
    return validate(_read_json(path))


def load_colour(path: Path) -> dict:
    """Parse and validate `design/colour.json`; raise `TokenError` when it is wrong."""
    return validate_colour(_read_json(path))


def load_themes(path: Path, colour: dict) -> list[dict]:
    """Parse and validate `design/themes.json`; raise `TokenError` when it is wrong."""
    return validate_themes(_read_json(path), colour)


def fmt_num(value: int | float) -> str:
    """`16`, `16.0` -> `"16"`; `0.35` -> `"0.35"` (shortest round-trip repr)."""
    if isinstance(value, int):
        return str(value)
    return str(int(value)) if value.is_integer() else repr(value)


TS_OUTPUT = Path("frontend/src/theme/generated/tokens.ts")
TS_HEADER = (
    "// @generated by design/gen/gen_tokens.py from design/tokens.json.\n"
    "// Do not edit by hand: change the source or the generator and re-run it."
)
TS_IDENTIFIER = re.compile(r"[A-Za-z_$][A-Za-z0-9_$]*")


def _ts_key(key: str) -> str:
    """Quote keys that are not JavaScript identifiers (`2xs`, `2xl`)."""
    return key if TS_IDENTIFIER.fullmatch(key) else _ts_string(key)


def _ts_string(value: str) -> str:
    return "'" + value.replace("\\", "\\\\").replace("'", "\\'") + "'"


def _ts_scalar(value: object) -> str:
    return _ts_string(value) if isinstance(value, str) else fmt_num(value)


def _ts_text_style(style: dict, fonts: dict) -> str:
    """One line, with the font key resolved to the family name."""
    fields = (
        f"family: {_ts_string(fonts[style['font']])}",
        f"size: {fmt_num(style['size'])}",
        f"line: {fmt_num(style['line'])}",
        f"weight: {fmt_num(style['weight'])}",
    )
    return "{ " + ", ".join(fields) + " }"


def _ts_shadow_css(shadow: dict, alpha_field: str = "alpha") -> str:
    """The equivalent CSS `box-shadow` value (zero lengths carry no unit)."""
    lengths = " ".join(
        "0" if shadow[field] == 0 else f"{fmt_num(shadow[field])}px"
        for field in ("x", "y", "blur")
    )
    return f"{lengths} rgba(0, 0, 0, {fmt_num(shadow[alpha_field])})"


def _ts_group_lines(name: str, group: dict, fonts: dict) -> list[str]:
    """Entries of one token group at one level of nesting, trailing comma included."""
    if name == "shadow":
        lines = []
        for key, shadow in group.items():
            lines.append(f"    {_ts_key(key)}: {{")
            for field in SHADOW_FIELDS:
                lines.append(f"      {field}: {fmt_num(shadow[field])},")
            lines.append(f"      css: {_ts_string(_ts_shadow_css(shadow))},")
            lines.append(f"      cssLight: {_ts_string(_ts_shadow_css(shadow, 'alphaLight'))},")
            lines.append("    },")
        return lines
    if name == "density":
        lines = []
        for key, density in group.items():
            lines.append(f"    {_ts_key(key)}: {{")
            for field in DENSITY_FIELDS:
                value = density[field]
                if isinstance(value, dict):
                    inner = ", ".join(f"{_ts_key(k)}: {_ts_scalar(v)}" for k, v in value.items())
                    lines.append(f"      {field}: {{ {inner} }},")
                else:
                    lines.append(f"      {field}: {_ts_scalar(value)},")
            lines.append("    },")
        return lines
    lines = []
    for key, value in group.items():
        if name == "text":
            value = _ts_text_style(value, fonts)
        else:
            value = _ts_scalar(value)
        lines.append(f"    {_ts_key(key)}: {value},")
    return lines


def render_ts(tokens: dict) -> str:
    """Render the web client's token module: two-space indent, single quotes."""
    lines = [TS_HEADER, "", "export const tokens = {"]
    for name in GROUPS:
        lines.append(f"  {name}: {{")
        lines.extend(_ts_group_lines(name, tokens[name], tokens["font"]))
        lines.append("  },")
    lines.extend(
        [
            "} as const;",
            "",
            "export type Tokens = typeof tokens;",
            "export type TextStyleName = keyof typeof tokens.text;",
        ]
    )
    return "\n".join(lines) + "\n"


OUTPUTS[TS_OUTPUT] = lambda sources: render_ts(sources["tokens"])

RS_OUTPUT = Path("native/crates/semaphore-design/src/lounge.rs")
RS_HEADER = (
    "// @generated by design/gen/gen_tokens.py from design/tokens.json.\n"
    "// Do not edit by hand: change the source or the generator and re-run it."
)
# The unit each group's constants carry, for the doc comment.
RS_UNITS = {
    "space": "px",
    "radius": "px",
    "control": "px",
    "font": "font family",
    "text": "px size and line height, font weight",
    "shadow": "px offsets and blur, alpha of black",
    "motion": "ms",
    "breakpoint": "px",
    "layout": "px",
    "icon": "px",
    "avatar": "px",
    "border": "px",
    "state": "alpha, 0 to 1",
    "density": "px",
}
RS_STRUCTS = """\
/// A text style: the resolved font family, px size and line height, and weight.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub family: &'static str,
    pub size: f32,
    pub line_height: f32,
    pub weight: u16,
}

/// A black shadow: px offsets and blur, and an alpha from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub alpha: f32,
    /// The alpha in light mode, where the same shadow is far less opaque.
    pub alpha_light: f32,
}"""


def _rs_float(value: int | float) -> str:
    """An `f32` literal: `fmt_num` drops the point after an integer, Rust requires it."""
    text = fmt_num(value)
    return text if "." in text or "e" in text else text + ".0"


def _rs_name(group: str, key: str) -> str:
    """`text.bodyStrong` -> `TEXT_BODY_STRONG`; motion carries its unit in the name."""
    name = re.sub(r"(?<!^)(?=[A-Z])", "_", key).upper()
    suffix = "_MS" if group == "motion" else ""
    return f"{group.upper()}_{name}{suffix}"


def _rs_group_lines(name: str, group: dict, fonts: dict) -> list[str]:
    """One group's constants, each with a doc comment and followed by a blank line."""
    if name == "density":
        lines = []
        for key, density in group.items():
            for field in DENSITY_FIELDS:
                value = density[field]
                entries = value.items() if isinstance(value, dict) else [(None, value)]
                for size, number in entries:
                    token = f"{name}.{key}.{field}" + (f".{size}" if size else "")
                    ident = _rs_name(name, f"{key}_{field}" + (f"_{size}" if size else ""))
                    ident = ident.replace("__", "_")
                    lines += [
                        f"/// `{token}`, {RS_UNITS[name]}.",
                        f"pub const {ident}: f32 = {_rs_float(number)};",
                        "",
                    ]
        return lines
    lines = []
    for key, value in group.items():
        ident = _rs_name(name, key)
        doc = f"/// `{name}.{key}`, {RS_UNITS[name]}."
        if name == "font":
            lines += [doc, f'pub const {ident}: &str = "{value}";']
        elif name == "text":
            lines += [doc, f"pub const {ident}: TextStyle = TextStyle {{"]
            lines += [
                f'    family: "{fonts[value["font"]]}",',
                f"    size: {_rs_float(value['size'])},",
                f"    line_height: {_rs_float(value['line'])},",
                f"    weight: {fmt_num(value['weight'])},",
                "};",
            ]
        elif name == "shadow":
            lines += [doc, f"pub const {ident}: Shadow = Shadow {{"]
            lines += [
                f"    {'alpha_light' if field == 'alphaLight' else field}: {_rs_float(value[field])},"
                for field in SHADOW_FIELDS
            ]
            lines += ["};"]
        elif name == "motion":
            lines += [doc, f"pub const {ident}: u32 = {fmt_num(value)};"]
        else:
            lines += [doc, f"pub const {ident}: f32 = {_rs_float(value)};"]
        lines.append("")
    return lines


def render_rs(tokens: dict) -> str:
    """Render the Rust client's token module: four-space indent, `f32` literals."""
    lines = [
        RS_HEADER,
        "",
        "//! The design tokens, generated for the Rust client.",
        "//!",
        "//! Text styles resolve their font key to the family name; shadows are black with an",
        "//! alpha from 0 to 1.",
        "",
        RS_STRUCTS,
        "",
    ]
    for name in GROUPS:
        lines.extend(_rs_group_lines(name, tokens[name], tokens["font"]))
    return "\n".join(lines).rstrip("\n") + "\n"


OUTPUTS[RS_OUTPUT] = lambda sources: render_rs(sources["tokens"])

KT_OUTPUT = Path(
    "native/android/kit/src/main/java/app/semaphorechat/android/design/Tokens.kt"
)
KT_HEADER = (
    "// @generated by design/gen/gen_tokens.py from design/tokens.json and design/colour.json.\n"
    "// Do not edit by hand: change the source or the generator and re-run it.\n"
    "// Regenerate with: python3 design/gen/gen_tokens.py"
)
# The unit each group's values carry, for the doc comment.
KT_UNITS = {
    "space": "dp",
    "radius": "dp",
    "control": "dp",
    "font": "font family",
    "text": "sp size and line height, font weight",
    "shadow": "dp offsets and blur, alpha of black",
    "motion": "ms",
    "breakpoint": "dp",
    "layout": "dp",
    "icon": "dp",
    "avatar": "dp",
    "border": "dp",
    "state": "alpha, 0 to 1",
    "density": "dp",
}
# A Kotlin identifier cannot start with a digit, so a key that does spells its
# digits out: `space.2xs` is `Space.TwoXs`.
KT_DIGITS = ("Zero", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine")
# The groups nest inside one `Tokens` object rather than being top-level objects:
# a screen imports Compose's own `Text`, `Icon` and `Surface` unqualified, and a
# top-level object of the same name would make every such file ambiguous.
# The palette's roles are derived per community by the core, so this file carries
# only `colour.json`'s fixed colours, the status and people ones.


def _kt_pascal(name: str) -> str:
    """`space` -> `Space`, `2xs` -> `TwoXs`, `bodyXL` -> `BodyXL`."""
    word = ""
    while name[:1].isdigit():
        word += KT_DIGITS[int(name[0])]
        name = name[1:]
    return word + name[:1].upper() + name[1:]


def _kt_name(group: str, key: str) -> str:
    """`text.bodyStrong` -> `BodyStrong`; motion carries its unit in the name."""
    name = _kt_pascal(key)
    return name + "Ms" if group == "motion" else name


def _kt_string(value: str) -> str:
    """A double-quoted Kotlin string literal, with `$`, `"` and `\\` escaped."""
    escaped = value.replace("\\", "\\\\").replace('"', '\\"').replace("$", "\\$")
    return f'"{escaped}"'


# `Int.dp`/`Int.sp` take an Int: a whole number outside that range would be a
# Long literal (`3000000000.dp`) with no such extension, so it is written as a
# Float, and a number beyond Float's range is rejected rather than emitted.
KT_INT_MIN = -(2**31)
KT_INT_MAX = 2**31 - 1
KT_FLOAT_MAX = 3.4028234663852886e38


def _kt_unit(value: int | float, unit: str, path: str) -> str:
    """A `Dp`/`TextUnit` literal: an Int when it fits, a Float when it does not."""
    if float(value).is_integer():
        whole = int(value)
        if KT_INT_MIN <= whole <= KT_INT_MAX:
            return f"{whole}.{unit}"
    if abs(value) > KT_FLOAT_MAX:
        _fail(path, f"{fmt_num(value)} is beyond Kotlin's Float range, got {value!r}")
    return f"{fmt_num(value)}f.{unit}"


def _kt_dp(value: int | float, path: str) -> str:
    """A `Dp` literal: `16.dp`, `2.5f.dp` (a fraction) and `3000000000f.dp` (past Int)."""
    return _kt_unit(value, "dp", path)


def _kt_sp(value: int | float, path: str) -> str:
    """A `TextUnit` in sp: `15.sp`, and `12.5f.sp` for a fraction."""
    return _kt_unit(value, "sp", path)


def _kt_float(value: int | float) -> str:
    """A Kotlin `Float` literal: `0.35f`, `1f`."""
    return fmt_num(value) + "f"


def _kt_colour(value: str) -> str:
    """`#3DDC84` -> `Color(0xFF3DDC84)`: every design colour is opaque."""
    return f"Color(0xFF{value[1:].upper()})"


def _kt_group_lines(name: str, group: dict, fonts: dict) -> list[str]:
    """One group's properties, each with a doc comment naming its source token."""
    if name == "density":
        lines = []
        for key, density in group.items():
            lines.append(f"        /** `{name}.{key}`: the values a {key} client uses for these names. */")
            lines.append(f"        object {_kt_pascal(key)} {{")
            for field in DENSITY_FIELDS:
                value = density[field]
                if isinstance(value, dict):
                    lines.append(f"            object {_kt_pascal(field)} {{")
                    for size, number in value.items():
                        lines.append(f"                /** `{name}.{key}.{field}.{size}`, dp. */")
                        lines.append(
                            f"                val {_kt_pascal(size)}: Dp = "
                            f"{_kt_dp(number, f'{name}.{key}.{field}.{size}')}"
                        )
                    lines.append("            }")
                else:
                    lines.append(f"            /** `{name}.{key}.{field}`, dp. */")
                    lines.append(
                        f"            val {_kt_pascal(field)}: Dp = "
                        f"{_kt_dp(value, f'{name}.{key}.{field}')}"
                    )
            lines.append("        }")
        return lines
    lines = []
    members: dict[str, str] = {}
    for key, value in group.items():
        member = _kt_name(name, key)
        # Two keys can spell the same identifier (`2xs` and `twoXs` both give
        # `TwoXs`); Kotlin would refuse the object, so say which pair.
        if member in members:
            _fail(
                f"{name}.{key}",
                f"Kotlin member '{member}' is already used by '{name}.{members[member]}'",
            )
        members[member] = key
        path = f"{name}.{key}"
        lines.append(f"        /** `{name}.{key}`, {KT_UNITS[name]}. */")
        if name == "font":
            lines.append(f"        val {member}: String = {_kt_string(value)}")
        elif name == "text":
            lines.append(f"        val {member}: TokenTextStyle = TokenTextStyle(")
            lines += [
                f"            family = {_kt_string(fonts[value['font']])},",
                f"            size = {_kt_sp(value['size'], f'{path}.size')},",
                f"            lineHeight = {_kt_sp(value['line'], f'{path}.line')},",
                f"            weight = FontWeight.W{fmt_num(value['weight'])},",
                "        )",
            ]
        elif name == "shadow":
            lines.append(f"        val {member}: TokenShadow = TokenShadow(")
            lines += [
                f"            x = {_kt_dp(value['x'], f'{path}.x')},",
                f"            y = {_kt_dp(value['y'], f'{path}.y')},",
                f"            blur = {_kt_dp(value['blur'], f'{path}.blur')},",
                f"            alpha = {_kt_float(value['alpha'])},",
                f"            alphaLight = {_kt_float(value['alphaLight'])},",
                "        )",
            ]
        elif name == "motion":
            lines.append(f"        val {member}: Long = {fmt_num(value)}L")
        elif name == "state":
            lines.append(f"        val {member}: Float = {_kt_float(value)}")
        else:
            lines.append(f"        val {member}: Dp = {_kt_dp(value, path)}")
    return lines


def render_kt(tokens: dict, colour: dict) -> str:
    """Render the Android client's token module: Compose `Dp`, `sp`, `Color` and ms."""
    lines = [
        KT_HEADER,
        "",
        "package app.semaphorechat.android.design",
        "",
        "import androidx.compose.ui.graphics.Color",
        "import androidx.compose.ui.text.font.FontWeight",
        "import androidx.compose.ui.unit.Dp",
        "import androidx.compose.ui.unit.TextUnit",
        "import androidx.compose.ui.unit.dp",
        "import androidx.compose.ui.unit.sp",
        "",
        "/** A text style: the resolved font family, size and line height in sp, and weight. */",
        "data class TokenTextStyle(",
        "    val family: String,",
        "    val size: TextUnit,",
        "    val lineHeight: TextUnit,",
        "    val weight: FontWeight,",
        ")",
        "",
        "/** A black shadow: dp offsets and blur, and an alpha from 0 to 1. */",
        "data class TokenShadow(",
        "    val x: Dp,",
        "    val y: Dp,",
        "    val blur: Dp,",
        "    val alpha: Float,",
        "    /** The alpha in light mode, where the same shadow is far less opaque. */",
        "    val alphaLight: Float,",
        ")",
        "",
        "/**",
        " * The design tokens, generated for the Android client.",
        " *",
        " * One object per group under [Tokens]: `tokens.space.lg` is `Tokens.Space.Lg`,",
        " * `space.2xs` is `Tokens.Space.TwoXs` and `motion.fast` is `Tokens.Motion.FastMs`.",
        " * Lengths are `Dp` and the web's px map 1:1, text sizes and line heights are `TextUnit`",
        " * in sp, and durations are milliseconds.",
        " *",
        " * The palette's roles are derived by the client core and arrive through the FFI",
        " * surface; only the fixed status colours and the frozen avatar colours are here.",
        " */",
        "object Tokens {",
    ]
    for name in GROUPS:
        lines.extend(["", f"    object {_kt_pascal(name)} {{"])
        lines.extend(_kt_group_lines(name, tokens[name], tokens["font"]))
        lines.append("    }")
    lines.extend(
        [
            "",
            "    /** The fixed status colours, from `colour.status`. */",
            "    object Status {",
        ]
    )
    for name in COLOUR_STATUS:
        lines.append(f"        /** `colour.status.{name}`. */")
        lines.append(f"        val {_kt_pascal(name)}: Color = {_kt_colour(colour['status'][name])}")
    lines.extend(
        [
            "    }",
            "",
            "    /**",
            "     * The frozen avatar colours, from `colour.people.colours`: a person's is",
            "     * `Colours[fnv1a32(utf8(id)) % Colours.size]`. Frozen: a change re-colours everyone.",
            "     */",
            "    object People {",
            "        val Colours: List<Color> = listOf(",
        ]
    )
    lines.extend(f"            {_kt_colour(value)}," for value in colour["people"]["colours"])
    lines.extend(["        )", "    }", "}"])
    return "\n".join(lines) + "\n"


OUTPUTS[KT_OUTPUT] = lambda sources: render_kt(sources["tokens"], sources["colour"])


COLOUR_VECTORS_OUTPUT = Path("design") / "vectors" / "colour.json"
COLOUR_TS_OUTPUT = Path("frontend/src/theme/generated/colourVectors.ts")
COLOUR_PARAMS_OUTPUT = Path("frontend/src/theme/generated/colourParams.ts")
COLOUR_HEADER = (
    "// @generated by design/gen/gen_tokens.py from design/colour.json.\n"
    "// Do not edit by hand: change the source or the generator and re-run it."
)
# The vectors keep the base as written; the ports accept either hex case.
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


def colour_vectors(sources: dict) -> list[dict]:
    """Every base x mode x intensity, in that nesting order, with its derived palette.

    The palette comes from `colour_ref.derive`, the definition of the algorithm;
    `run` validates the same `design/colour.json` the reference reads.
    """
    # Imported here, not at module load: `colour_ref` parses `design/colour.json`
    # on import, and `run` has validated that file before any renderer runs.
    import colour_ref

    vectors = []
    for base in VECTOR_BASES:
        for mode in COLOUR_MODES:
            for intensity in COLOUR_INTENSITIES:
                palette = colour_ref.derive(base, mode, intensity)
                vectors.append(
                    {
                        "base": base,
                        "mode": mode,
                        "intensity": intensity,
                        "roles": {role: palette[role] for role in ROLES},
                    }
                )
    return vectors


def render_colour_vectors(sources: dict) -> str:
    """Render the shared vectors as JSON: two-space indent, `roles` in ROLES order."""
    return json.dumps(colour_vectors(sources), indent=2) + "\n"


def render_colour_vectors_ts(sources: dict) -> str:
    """Render the same vectors for the web client: single quotes, `as const`."""
    lines = [COLOUR_HEADER, "", "export const colourVectors = ["]
    for vector in colour_vectors(sources):
        lines.append("  {")
        lines.append(f"    base: {_ts_string(vector['base'])},")
        lines.append(f"    mode: {_ts_string(vector['mode'])},")
        lines.append(f"    intensity: {_ts_string(vector['intensity'])},")
        lines.append("    roles: {")
        for role, value in vector["roles"].items():
            lines.append(f"      {role}: {_ts_string(value)},")
        lines.append("    },")
        lines.append("  },")
    lines.append("] as const;")
    return "\n".join(lines) + "\n"


OUTPUTS[COLOUR_VECTORS_OUTPUT] = render_colour_vectors
OUTPUTS[COLOUR_TS_OUTPUT] = render_colour_vectors_ts


def _number_list(values: list[int | float]) -> str:
    """A tuple literal: `[0.183, 0.004]`."""
    return "[" + ", ".join(fmt_num(value) for value in values) + "]"


def _rs_number_list(values: list[int | float]) -> str:
    """An `[f64; N]` literal: every element a float, `[0.2, 0.0]`."""
    return "[" + ", ".join(_rs_float(value) for value in values) + "]"


def _shade_names(colour: dict) -> list[str]:
    """Every shade of either mode, once each."""
    return list(dict.fromkeys(name for mode in COLOUR_MODES for name in colour["shades"][mode]))


def render_colour_params_ts(sources: dict) -> str:
    """Render the derivation parameters for the web client: tuples, `as const`."""
    colour = sources["colour"]
    lines = [COLOUR_HEADER, "", "export const colourRoles = ["]
    lines.extend(f"  {_ts_string(role)}," for role in ROLES)
    lines.extend(["] as const;", ""])
    lines.append(
        "export const colourModes = [" + ", ".join(_ts_string(m) for m in COLOUR_MODES) + "] as const;"
    )
    lines.append(
        "export const colourIntensities = ["
        + ", ".join(_ts_string(i) for i in COLOUR_INTENSITIES)
        + "] as const;"
    )
    shades = _shade_names(colour)
    lines.append(
        "export const colourShades = [" + ", ".join(_ts_string(n) for n in shades) + "] as const;"
    )
    lines.extend(["", "export const colourParams = {"])
    lines.append(f"  accentMovedL: {fmt_num(colour['accentMovedL'])},")
    lines.append(f"  customTint: {_number_list(colour['customTint'])},")
    lines.append("  themeAccentL: {")
    lines.extend(
        f"    {mode}: {_number_list(colour['theme']['accentL'][mode])}," for mode in COLOUR_MODES
    )
    lines.append("  },")
    lines.append("  shades: {")
    for mode in COLOUR_MODES:
        lines.append(f"    {mode}: {{")
        for name, ladder in colour["shades"][mode].items():
            pairs = ", ".join(f"{role}: {_number_list(ladder[role])}" for role in ladder)
            lines.append(f"      {name}: {{{' ' + pairs + ' ' if pairs else ''}}},")
        lines.append("    },")
    lines.append("  },")
    lines.append(f"  chromaReference: {fmt_num(colour['chromaReference'])},")
    lines.append("  intensity: {")
    lines.extend(
        f"    {name}: {fmt_num(colour['intensity'][name])}," for name in COLOUR_INTENSITIES
    )
    lines.append("  },")
    lines.append(f"  accentTextContrast: {fmt_num(colour['accentTextContrast'])},")
    for name in ("ink", "paper"):
        lines.append(f"  {name}: {_number_list(colour[name])},")
    lines.append("  status: {")
    lines.extend(
        f"    {name}: {_ts_string(colour['status'][name])}," for name in COLOUR_STATUS
    )
    lines.append("  },")
    lines.append(
        "  people: [" + ", ".join(_ts_string(c) for c in colour["people"]["colours"]) + "],"
    )
    lines.append(
        "  code: { "
        + ", ".join(f"{name}: {_ts_string(colour['code'][name])}" for name in FIXED_CODE)
        + " },"
    )
    lines.append("  modes: {")
    for mode in COLOUR_MODES:
        lines.append(f"    {mode}: {{")
        lines.extend(
            f"      {field}: {_number_list(colour['modes'][mode][field])},"
            for field in COLOUR_MODE_FIELDS
        )
        lines.append("    },")
    lines.append("  },")
    lines.append("} as const;")
    return "\n".join(lines) + "\n"


OUTPUTS[COLOUR_PARAMS_OUTPUT] = render_colour_params_ts

COLOUR_RS_PARAMS_OUTPUT = Path("native/crates/semaphore-design/src/colour_params.rs")
COLOUR_RS_VECTORS_OUTPUT = Path("native/crates/semaphore-design/src/colour_vectors.rs")
RS_MODE_VARIANTS = {"dark": "Dark", "light": "Light"}
RS_INTENSITY_VARIANTS = {"minimal": "Minimal", "balanced": "Balanced", "vibrant": "Vibrant"}
# Rust field -> source field, with the doc comment the struct carries.
RS_MODE_PARAMS = (
    ("ground", "ground", "The window background: OKLab lightness and chroma."),
    ("surface", "surface", "Islands and panels."),
    ("fill", "fill", "Cards, fields and hover."),
    ("hairline", "hairline", "Borders and dividers."),
    ("text", "text", "Primary text."),
    ("text_secondary", "textSecondary", "Secondary text."),
    ("text_dim", "textDim", "Dim text."),
    ("accent_l", "accentL", "The accent's allowed lightness range, low to high."),
    ("scrim", "scrim", "Scrim OKLab lightness and chroma, and its alpha."),
)


def _rs_rgb(value: str) -> str:
    """`#RRGGBB` -> `0xrrggbb`, the `STATUS` form."""
    return f"0x{int(value[1:], 16):06x}"


def _rs_rgba(value: str) -> str:
    """`#rrggbb` -> `0xrrggbbff`; `#rrggbbaa` -> `0xrrggbbaa`, the vector form."""
    digits = value[1:]
    if len(digits) == 6:
        digits += "ff"
    return "0x" + digits.lower()


def render_colour_params_rs(sources: dict) -> str:
    """Render the derivation parameters for the Rust client: `f64`, `u32` hex."""
    colour = sources["colour"]
    ink = _rs_number_list(colour["ink"])
    paper = _rs_number_list(colour["paper"])
    status = ", ".join(_rs_rgb(colour["status"][name]) for name in COLOUR_STATUS)
    lines = [
        COLOUR_HEADER,
        "",
        "//! The palette derivation parameters, generated for the Rust client.",
        "//!",
        "//! `design/gen/colour_ref.py` holds the same numbers; `derive` reads these.",
        "",
        "/// `colour.chromaReference`: the chroma a fully saturated base is scaled to.",
        f"pub const CHROMA_REFERENCE: f64 = {_rs_float(colour['chromaReference'])};",
        "",
        "/// `colour.intensity`: minimal, balanced, vibrant.",
        "pub const INTENSITY: [f64; 3] = ["
        + ", ".join(_rs_float(colour["intensity"][name]) for name in COLOUR_INTENSITIES)
        + "];",
        "",
        "/// `colour.accentTextContrast`: the contrast accent text must reach on every surface.",
        f"pub const ACCENT_TEXT_CONTRAST: f64 = {_rs_float(colour['accentTextContrast'])};",
        "",
        "/// `colour.ink`: the OKLab lightness and chroma of the dark ink.",
        f"pub const INK: [f64; 2] = {ink};",
        "/// `colour.paper`: the OKLab lightness and chroma of the light paper.",
        f"pub const PAPER: [f64; 2] = {paper};",
        "",
        "/// `colour.accentMovedL`: how far in OKLab lightness an accent has moved before it shows.",
        f"pub const ACCENT_MOVED_L: f64 = {_rs_float(colour['accentMovedL'])};",
        "",
        "/// `colour.status`: positive, warning and danger as `0xRRGGBB`.",
        f"pub const STATUS: [u32; 3] = [{status}];",
        "",
        "/// `colour.people.colours`: people's avatar colours as `0xRRGGBB`, frozen. A person's",
        "/// colour is `PEOPLE[fnv1a32(utf8(id)) % 9]` (see `design/vectors/person-colour.json`).",
        # rustfmt's layout for an array of short literals: one indented line, trailing comma.
        f"pub const PEOPLE: [u32; {len(colour['people']['colours'])}] = [",
        "    " + " ".join(_rs_rgb(c) + "," for c in colour["people"]["colours"]),
        "];",
        "",
        "/// `colour.code.ink`: a QrCode's dark modules, black in every theme.",
        f"pub const CODE_INK: u32 = {_rs_rgb(colour['code']['ink'])};",
        "/// `colour.code.paper`: a QrCode's ground and quiet zone, white in every theme.",
        f"pub const CODE_PAPER: u32 = {_rs_rgb(colour['code']['paper'])};",
        "",
        "/// One mode's derivation parameters.",
        "#[derive(Debug, Clone, Copy, PartialEq)]",
        "pub struct ModeParams {",
    ]
    for field, source, doc in RS_MODE_PARAMS:
        lines.append(f"    /// `{source}`: {doc}")
        length = 3 if source == "scrim" else 2
        lines.append(f"    pub {field}: [f64; {length}],")
    lines.append("}")
    for name, constant in (("dark", "DARK"), ("light", "LIGHT")):
        mode = colour["modes"][name]
        lines.extend(
            [
                "",
                f"/// The {name} mode's parameters.",
                f"pub const {constant}: ModeParams = ModeParams {{",
            ]
        )
        lines.extend(
            f"    {field}: {_rs_number_list(mode[source])}," for field, source, _ in RS_MODE_PARAMS
        )
        lines.append("};")
    lines.extend(
        [
            "",
            "/// The range a custom look's tint is clamped to (`colour.customTint`).",
            f"pub const CUSTOM_TINT: [f64; 2] = {_rs_number_list(colour['customTint'])};",
        ]
    )
    for mode in COLOUR_MODES:
        lines.extend(
            [
                "",
                f"/// The {mode} accent lightness range of themes and custom looks.",
                f"pub const {mode.upper()}_THEME_ACCENT_L: [f64; 2] = "
                f"{_rs_number_list(colour['theme']['accentL'][mode])};",
            ]
        )
    for mode in COLOUR_MODES:
        names = [n for n in colour["shades"][mode] if n != "normal"]
        lines.extend(
            [
                "",
                f"/// The {mode} mode's shades besides normal: ground, surface, fill, hairline.",
                "#[rustfmt::skip]",
                f"pub const {mode.upper()}_SHADES: [(&str, [[f64; 2]; 4]); {len(names)}] = [",
            ]
        )
        for name in names:
            ladder = colour["shades"][mode][name]
            pairs = ", ".join(_rs_number_list(ladder[role]) for role in SHADE_ROLES)
            lines.append(f'    ("{name}", [{pairs}]),')
        lines.append("];")
    return "\n".join(lines) + "\n"


OUTPUTS[COLOUR_RS_PARAMS_OUTPUT] = render_colour_params_rs


def render_colour_vectors_rs(sources: dict) -> str:
    """Render the shared vectors for the Rust client: one `0xRRGGBBAA` row each.

    `#[rustfmt::skip]` keeps the base, mode and intensity on one line with the
    role array they belong to; rustfmt would otherwise split every row.
    """
    lines = [
        COLOUR_HEADER,
        "",
        "//! The shared palette vectors, generated from `design/colour.json`.",
        "//!",
        f"//! Each row is a base, a mode, an intensity and its {len(ROLES)} roles in `ROLES` order.",
        "",
        "/// Every base x mode x intensity, in `design/vectors/colour.json` order.",
        "#[rustfmt::skip]",
        "pub(crate) const VECTORS: "
        f"&[(&str, crate::Mode, crate::Intensity, [u32; {len(ROLES)}])] = &[",
    ]
    for vector in colour_vectors(sources):
        lines.append(
            f'    ("{vector["base"]}", crate::Mode::{RS_MODE_VARIANTS[vector["mode"]]}, '
            f'crate::Intensity::{RS_INTENSITY_VARIANTS[vector["intensity"]]}, ['
        )
        values = [_rs_rgba(vector["roles"][role]) + "," for role in ROLES]
        for start in range(0, len(values), 8):
            lines.append("        " + " ".join(values[start : start + 8]))
        lines.append("    ]),")
    lines.append("];")
    return "\n".join(lines) + "\n"


OUTPUTS[COLOUR_RS_VECTORS_OUTPUT] = render_colour_vectors_rs

CUSTOM_VECTORS_OUTPUT = Path("design") / "vectors" / "custom-colour.json"
CUSTOM_TS_OUTPUT = Path("frontend/src/theme/generated/customColourVectors.ts")
CUSTOM_RS_OUTPUT = Path("native/crates/semaphore-design/src/custom_colour_vectors.rs")
# (base, accent): one colour twice, black, white, mid grey and the pure hues on each other,
# the default, and two ordinary pairs.
CUSTOM_VECTOR_PAIRS = [
    ("#8E75FF", "#8E75FF"),
    ("#000000", "#000000"),
    ("#ffffff", "#ffffff"),
    ("#808080", "#808080"),
    ("#ffff00", "#ffff00"),
    ("#0000ff", "#0000ff"),
    ("#000000", "#ffffff"),
    ("#ffffff", "#000000"),
    ("#ffff00", "#0000ff"),
    ("#0000ff", "#ffff00"),
    ("#1e3a5f", "#ffb547"),
    ("#10b981", "#5a3420"),
]


# Every third one pairs with every shade: below and above the clamp, its ends, and tints that are
# not whole numbers.
CUSTOM_VECTOR_TINTS = [0.5, 1, 1.7, 2.5, 2.6, 3.3333333333333335, 4.45, 5, 6, 7.5]


def custom_vectors(sources: dict) -> list[dict]:
    """What `colour_ref.derive_custom` makes of every pair x mode x shade, each at two of the
    tints, then of the custom look copied from every theme without high contrast."""
    import colour_ref

    cases = []
    step = 0
    for base, accent in CUSTOM_VECTOR_PAIRS:
        for mode in COLOUR_MODES:
            for shade in sources["colour"]["shades"][mode]:
                for _ in range(2):
                    tint = CUSTOM_VECTOR_TINTS[step % len(CUSTOM_VECTOR_TINTS)]
                    cases.append((base, accent, mode, tint, shade))
                    step += 1
    cases.extend(
        (t["base"], t["accent"], t["mode"], t["tint"], t.get("shade", "normal"))
        for t in sources["themes"]
        if t.get("contrast") != "high"
    )
    vectors = []
    for base, accent, mode, tint, shade in cases:
        palette, moved = colour_ref.derive_custom(base, accent, mode, tint, shade)
        vectors.append(
            {
                "base": base,
                "accent": accent,
                "mode": mode,
                "tint": tint,
                "shade": shade,
                "moved": moved,
                "roles": {role: palette[role] for role in ROLES},
            }
        )
    return vectors


def render_custom_vectors(sources: dict) -> str:
    return json.dumps(custom_vectors(sources), indent=2) + "\n"


def render_custom_vectors_ts(sources: dict) -> str:
    """A copy for the web client, one vector per line: single quotes, `as const`."""
    lines = [COLOUR_HEADER, "", "export const customColourVectors = ["]
    for v in custom_vectors(sources):
        head = ", ".join(
            f"{key}: {_ts_string(v[key])}" for key in ("base", "accent", "mode", "shade")
        )
        head += f", tint: {fmt_num(v['tint'])}"
        moved = "null" if v["moved"] is None else _ts_string(v["moved"])
        roles = ", ".join(f"{role}: {_ts_string(value)}" for role, value in v["roles"].items())
        lines.append(f"  {{ {head}, moved: {moved}, roles: {{ {roles} }} }},")
    lines.append("] as const;")
    return "\n".join(lines) + "\n"


def render_custom_vectors_rs(sources: dict) -> str:
    count = len(ROLES)
    lines = [
        COLOUR_HEADER,
        "",
        "//! The shared custom-colour vectors (`design/vectors/custom-colour.json`).",
        "",
        "use crate::Mode;",
        "use crate::derive::{Moved, Shade};",
        "",
        "/// Base, accent, mode, tint, shade, how the accent moved, and the roles.",
        "pub(crate) type Row = (",
        "    &'static str,",
        "    &'static str,",
        "    Mode,",
        "    f64,",
        "    Shade,",
        "    Option<Moved>,",
        f"    [u32; {count}],",
        ");",
        "",
        "#[rustfmt::skip]",
        "pub(crate) const VECTORS: &[Row] = &[",
    ]
    for v in custom_vectors(sources):
        moved = "None" if v["moved"] is None else f"Some(Moved::{v['moved'].title()})"
        roles = ", ".join(_rs_rgba(v["roles"][role]) for role in ROLES)
        lines.append(
            f'    ("{v["base"]}", "{v["accent"]}", Mode::{v["mode"].title()}, '
            f'{float(v["tint"])!r}, Shade::{v["shade"].title()}, {moved}, [{roles}]),'
        )
    lines.append("];")
    return "\n".join(lines) + "\n"


OUTPUTS[CUSTOM_VECTORS_OUTPUT] = render_custom_vectors
OUTPUTS[CUSTOM_TS_OUTPUT] = render_custom_vectors_ts
OUTPUTS[CUSTOM_RS_OUTPUT] = render_custom_vectors_rs


THEMES_TS_OUTPUT = Path("shared/src/theme/generated/themes.ts")
THEMES_RS_OUTPUT = Path("native/crates/semaphore-design/src/themes.rs")
THEMES_HEADER = (
    "// @generated by design/gen/gen_tokens.py from design/themes.json and design/colour.json.\n"
    "// Do not edit by hand: change the source or the generator and re-run it."
)


def theme_rows(sources: dict) -> list[dict]:
    """Every theme finished: its recipe's identity, what an older app draws, and its palette.
    A theme that breaks a contrast promise is an error."""
    import colour_ref

    rows = []
    for theme in sources["themes"]:
        high = theme.get("contrast") == "high"
        palette = colour_ref.derive_theme(theme)
        broken = [
            f"{what} is {ratio:.2f}:1, needs {need}:1"
            for what, ratio, need in colour_ref.promises(palette, high)
            if ratio < need
        ]
        if broken:
            _fail(f"themes.{theme['id']}", "; ".join(broken))
        older_base, older_intensity = colour_ref.older_colour(theme, palette)
        rows.append(
            {
                **{key: theme[key] for key in ("id", "name", "line", "mode", "base", "accent")},
                "tint": theme["tint"],
                "shade": theme.get("shade", "normal"),
                "highContrast": high,
                "older": (older_base, older_intensity),
                "palette": {role: palette[role] for role in ROLES},
            }
        )
    return rows


def render_themes_ts(sources: dict) -> str:
    colour = sources["colour"]
    lines = [THEMES_HEADER, "", "/** Every shade each mode has. */", "export const themeShades = {"]
    for mode in COLOUR_MODES:
        names = ", ".join(_ts_string(name) for name in colour["shades"][mode])
        lines.append(f"  {mode}: [{names}],")
    lines.extend(
        [
            "} as const;",
            "",
            "export type ThemeShade = (typeof themeShades)[keyof typeof themeShades][number];",
            "",
            "/** The lowest and highest tint of a custom look. */",
            f"export const customTintRange = {_number_list(colour['customTint'])} as const;",
            "",
            "export interface ThemePalette {",
        ]
    )
    lines.extend(f"  readonly {role}: string;" for role in ROLES)
    lines.extend(
        [
            "}",
            "",
            "export interface NamedTheme {",
            "  /** Stored and sent by the server; never renamed or reused. */",
            "  readonly id: string;",
            "  readonly name: string;",
            "  readonly line: string;",
            "  readonly mode: 'dark' | 'light';",
            "  readonly highContrast: boolean;",
            "  /** The recipe's colours, tint and shade, to start a custom look from. */",
            "  readonly base: string;",
            "  readonly accent: string;",
            "  readonly tint: number;",
            "  readonly shade: ThemeShade;",
            "  /** What an app without themes draws instead. */",
            "  readonly older: {",
            "    readonly baseColor: string;",
            "    readonly intensity: 'minimal' | 'balanced' | 'vibrant';",
            "  };",
            "  readonly palette: ThemePalette;",
            "}",
            "",
            "export const namedThemes: readonly NamedTheme[] = [",
        ]
    )
    for row in theme_rows(sources):
        lines.append("  {")
        for key in ("id", "name", "line", "mode"):
            lines.append(f"    {key}: {_ts_string(row[key])},")
        lines.append(f"    highContrast: {'true' if row['highContrast'] else 'false'},")
        for key in ("base", "accent"):
            lines.append(f"    {key}: {_ts_string(row[key])},")
        lines.append(f"    tint: {fmt_num(row['tint'])},")
        lines.append(f"    shade: {_ts_string(row['shade'])},")
        base, intensity = row["older"]
        lines.append(
            f"    older: {{ baseColor: {_ts_string(base)}, intensity: {_ts_string(intensity)} }},"
        )
        lines.append("    palette: {")
        lines.extend(f"      {role}: {_ts_string(v)}," for role, v in row["palette"].items())
        lines.extend(["    },", "  },"])
    lines.append("];")
    return "\n".join(lines) + "\n"


def _snake(name: str) -> str:
    return re.sub(r"([A-Z])", lambda m: "_" + m.group(1).lower(), name)


def render_themes_rs(sources: dict) -> str:
    rows = theme_rows(sources)
    lines = [
        THEMES_HEADER,
        "",
        "//! The named themes, finished: a client looks one up and works out no colour.",
        "",
        "use crate::{Intensity, Mode, Palette, Rgba, Shade};",
        "",
        "/// One named theme.",
        "#[derive(Debug, Clone, Copy, PartialEq)]",
        "pub struct NamedTheme {",
        "    /// Stored and sent by the server; never renamed or reused.",
        "    pub id: &'static str,",
        "    pub name: &'static str,",
        "    pub line: &'static str,",
        "    pub mode: Mode,",
        "    pub high_contrast: bool,",
        "    /// The recipe's background colour, to start a custom palette from.",
        "    pub base: Rgba,",
        "    /// The recipe's accent colour, likewise.",
        "    pub accent: Rgba,",
        "    /// The recipe's tint and shade, likewise.",
        "    pub tint: f64,",
        "    pub shade: Shade,",
        "    /// The base colour an app without themes draws instead.",
        "    pub older_base: Rgba,",
        "    pub older_intensity: Intensity,",
        "    pub palette: Palette,",
        "}",
        "",
        "#[rustfmt::skip]",
        f"pub const THEMES: [NamedTheme; {len(rows)}] = [",
    ]
    rgba = lambda value: f"Rgba({_rs_rgba(value)})"
    for row in rows:
        base, intensity = row["older"]
        text = lambda key: json.dumps(row[key], ensure_ascii=False)
        lines.append("    NamedTheme {")
        lines.append(f"        id: {text('id')}, name: {text('name')},")
        lines.append(f"        line: {text('line')},")
        lines.append(
            f"        mode: Mode::{row['mode'].title()}, "
            f"high_contrast: {'true' if row['highContrast'] else 'false'},"
        )
        lines.append(f"        base: {rgba(row['base'])}, accent: {rgba(row['accent'])},")
        lines.append(
            f"        tint: {float(row['tint'])!r}, shade: Shade::{row['shade'].title()},"
        )
        lines.append(
            f"        older_base: {rgba(base)}, older_intensity: Intensity::{intensity.title()},"
        )
        lines.append("        palette: Palette {")
        lines.extend(
            f"            {_snake(role)}: {rgba(value)}," for role, value in row["palette"].items()
        )
        lines.extend(["        },", "    },"])
    lines.append("];")
    return "\n".join(lines) + "\n"


OUTPUTS[THEMES_TS_OUTPUT] = render_themes_ts
OUTPUTS[THEMES_RS_OUTPUT] = render_themes_rs

PERSON_VECTORS_OUTPUT = Path("design") / "vectors" / "person-colour.json"
PERSON_TS_OUTPUT = Path("frontend/src/theme/generated/personColourVectors.ts")
# Ids for the person-colour vectors: empty, short ASCII, case, UUIDs and cuids as the API sends them,
# and non-ASCII (the hash runs over UTF-8 bytes, not UTF-16 code units).
PERSON_VECTOR_IDS = [
    "",
    "a",
    "A",
    "foobar",
    "alexk",
    "3f2b8c1e-9d4a-4e6b-8f1c-2a7d5e9b0c13",
    "3F2B8C1E-9D4A-4E6B-8F1C-2A7D5E9B0C13",
    "00000000-0000-0000-0000-000000000000",
    "ffffffff-ffff-ffff-ffff-ffffffffffff",
    "a8098c1a-f86e-11da-bd1a-00112444be1e",
    "6ba7b810-9dad-11d1-80b4-00c04fd430c8",
    "0b1c2d3e-4f50-4617-8899-aabbccddeeff",
    "7d444840-9dc0-11d1-b245-5ffdce74fad2",
    "c56a4180-65aa-42ec-a945-5fd21dec0538",
    "e7f3a9b2-1c4d-4f8e-9a6b-3d2c1b0a9f8e",
    "1d5e7f9a-3b2c-4d6e-8f0a-1b3c5d7e9f2a",
    "9b8a7c6d-5e4f-4a3b-2c1d-0e9f8a7b6c5d",
    "4a6c8e0f-2b4d-4f6a-8c0e-2a4c6e8f0b1d",
    "clx1q2w3e0000abcd1234efgh",
    "ckz9y8x7w0001mnop5678qrst",
    "cm3k5l7j90002uvwx9012yzab",
    "cl0a1b2c30003cdef3456ghij",
    "zoë",
    "José",
    "Ångström",
    "名前",
    "😀",
    "dropbear 🎮",
    "user_with_underscore",
    "a much longer id with spaces, punctuation; and more words in it",
]


def person_vectors() -> list[dict]:
    """Each id with its FNV-1a hash, list index and colour, from `colour_ref`, the definition."""
    import colour_ref

    vectors = []
    colours = colour_ref.PARAMS["people"]["colours"]
    for user_id in PERSON_VECTOR_IDS:
        h = colour_ref.fnv1a32(user_id.encode("utf-8"))
        colour = colour_ref.person_colour(user_id)
        vectors.append(
            {
                "id": user_id,
                "fnv1a32": f"0x{h:08x}",
                "index": None if colour is None else h % len(colours),
                "colour": colour,
            }
        )
    return vectors


def render_person_vectors(sources: dict) -> str:
    """The shared person-colour vectors as JSON (UTF-8, not escaped)."""
    return json.dumps(person_vectors(), indent=2, ensure_ascii=False) + "\n"


def render_person_vectors_ts(sources: dict) -> str:
    """The same vectors for the web client (its test container mounts only frontend/)."""
    lines = [
        COLOUR_HEADER,
        "// A copy of design/vectors/person-colour.json; `gen_tokens.py --check` keeps them equal.",
        "",
        "export const personColourVectors: readonly {",
        "  id: string;",
        "  fnv1a32: string;",
        "  index: number | null;",
        "  colour: string | null;",
        "}[] = " + json.dumps(person_vectors(), indent=2, ensure_ascii=False) + ";",
    ]
    return "\n".join(lines) + "\n"


OUTPUTS[PERSON_VECTORS_OUTPUT] = render_person_vectors
OUTPUTS[PERSON_TS_OUTPUT] = render_person_vectors_ts

ROLE_VECTORS_OUTPUT = Path("design") / "vectors" / "role-colour.json"
ROLE_TS_OUTPUT = Path("frontend/src/theme/generated/roleColourVectors.ts")
ROLE_RS_OUTPUT = Path("native/crates/semaphore-design/src/role_colour_vectors.rs")
ROLE_VECTOR_BASES = ["#8E75FF", "#0d9488", "#ef4444", "#f59e0b", "#00ff00", "#0000ff"]
# Stored role colours for the vectors: the extremes, the pure hues, navy and pale yellow. The nine
# presets the editor offers (`colour.people.colours`) are added from the source.
ROLE_VECTOR_COLOURS = [
    "#000000",
    "#ffffff",
    "#808080",
    "#ff0000",
    "#00ff00",
    "#0000ff",
    "#ffff00",
    "#00ffff",
    "#ff00ff",
    "#000080",
    "#ffff66",
]


def role_vectors(sources: dict) -> list[dict]:
    """Every base x mode x intensity, each with every stored colour and what `colour_ref.role_colour`
    makes of it on that palette."""
    import colour_ref

    stored = ROLE_VECTOR_COLOURS + sources["colour"]["people"]["colours"]
    vectors = []
    for base in ROLE_VECTOR_BASES:
        for mode in COLOUR_MODES:
            for intensity in COLOUR_INTENSITIES:
                palette = colour_ref.derive(base, mode, intensity)
                vectors.append(
                    {
                        "base": base,
                        "mode": mode,
                        "intensity": intensity,
                        "colours": {c: colour_ref.role_colour(c, palette, mode) for c in stored},
                    }
                )
    return vectors


def render_role_vectors(sources: dict) -> str:
    return json.dumps(role_vectors(sources), indent=2) + "\n"


def render_role_vectors_ts(sources: dict) -> str:
    """A copy for the web client, whose test container cannot read `design/`."""
    lines = [
        "// @generated by design/gen/gen_tokens.py from design/colour.json.",
        "// Do not edit by hand: change the source or the generator and re-run it.",
        "",
        "// A copy of design/vectors/role-colour.json; `gen_tokens.py --check` keeps them equal.",
        "export const roleColourVectors: readonly {",
        "  base: string;",
        "  mode: 'dark' | 'light';",
        "  intensity: 'minimal' | 'balanced' | 'vibrant';",
        "  colours: Readonly<Record<string, string>>;",
        "}[] = " + json.dumps(role_vectors(sources), indent=2) + ";",
    ]
    return "\n".join(lines) + "\n"


def render_role_vectors_rs(sources: dict) -> str:
    lines = [
        "// @generated by design/gen/gen_tokens.py from design/colour.json.",
        "// Do not edit by hand: change the source or the generator and re-run it.",
        "",
        "//! The shared role-colour vectors (`design/vectors/role-colour.json`).",
        "//!",
        "//! Each row is a base, a mode, an intensity and `(stored colour, drawn colour)` pairs.",
        "",
        "/// One row of the vectors.",
        "pub(crate) type Row = (",
        "    &'static str,",
        "    crate::Mode,",
        "    crate::Intensity,",
        "    &'static [(&'static str, u32)],",
        ");",
        "",
        "#[rustfmt::skip]",
        "pub(crate) const VECTORS: &[Row] = &[",
    ]
    for vector in role_vectors(sources):
        lines.append(
            f'    ("{vector["base"]}", crate::Mode::{vector["mode"].title()}, '
            f'crate::Intensity::{vector["intensity"].title()}, &['
        )
        lines.extend(
            f'        ("{stored}", {_rs_rgba(drawn)}),' for stored, drawn in vector["colours"].items()
        )
        lines.append("    ]),")
    lines.append("];")
    return "\n".join(lines) + "\n"


OUTPUTS[ROLE_VECTORS_OUTPUT] = render_role_vectors
OUTPUTS[ROLE_TS_OUTPUT] = render_role_vectors_ts
OUTPUTS[ROLE_RS_OUTPUT] = render_role_vectors_rs


def _encoded(text: str) -> bytes:
    """UTF-8 with `\\n` line endings and exactly one trailing newline."""
    return text.replace("\r\n", "\n").encode("utf-8").rstrip(b"\r\n") + b"\n"


def _behaviour_module() -> ModuleType:
    """The behaviour renderer, imported when `run` needs it rather than at module load."""
    import gen_behaviour

    return gen_behaviour


def run(root: Path, check: bool) -> int:
    """Render every output below `root`; with `check`, only report drift."""
    root = Path(root)
    sources = {
        "tokens": load(root / SOURCE),
        "colour": load_colour(root / COLOUR_SOURCE),
    }
    sources["themes"] = load_themes(root / THEMES_SOURCE, sources["colour"])
    # Imported after the token and colour sources: a broken one must reach `main`
    # as one `error:` line, whatever state the icon module is in.
    icons = _icons_module()
    sources["icons"] = icons.load_icons(root)
    # The behaviour patterns resolve their durations against the loaded motion
    # tokens, and their vectors come from running `behaviour_ref` over each scenario.
    behaviour = _behaviour_module()
    sources["behaviour"] = behaviour.load_patterns(root, sources["tokens"])
    outputs = dict(OUTPUTS)
    outputs.update(icons.renderers(sources["icons"]))
    outputs.update(behaviour.renderers(sources["behaviour"]))
    # Render everything first so a failing renderer leaves no half-written output.
    rendered = [
        (Path(path), _encoded(render(sources))) for path, render in sorted(outputs.items())
    ]
    problems = 0
    for path, content in rendered:
        target = root / path
        if not check:
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(content)
            continue
        try:
            current = target.read_bytes()
        except FileNotFoundError:
            print(f"missing: {path.as_posix()}", file=sys.stderr)
            problems += 1
            continue
        if current != content:
            print(f"stale: {path.as_posix()}", file=sys.stderr)
            problems += 1
    # One asset per icon: a file left below the asset directory that is no longer
    # an output belongs to a removed icon, so it is stale too.
    for target in sorted(path for path in (root / icons.ASSET_ROOT).rglob("*") if path.is_file()):
        path = target.relative_to(root)
        if path in outputs:
            continue
        if check:
            print(f"stale: {path.as_posix()}", file=sys.stderr)
            problems += 1
        else:
            target.unlink()
    return 1 if problems else 0


def main(argv: list[str]) -> int:
    if argv not in ([], ["--check"]):
        print(USAGE, file=sys.stderr)
        return 2
    try:
        return run(ROOT, check=bool(argv))
    except (TokenError, OSError, OverflowError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
