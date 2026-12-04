# The native theme

The native client's theme is the design system's (`design/guide/tokens-and-colour.md`). A theme is
a base colour, a mode and an intensity (`semaphore_ui::theme::ThemeInput`).
`semaphore_design::derive_palette` turns them into the 16 colour roles. It is a port of
`design/gen/colour_ref.py` and is tested against the shared vectors in `design/vectors/colour.json`,
as the web's `derivePalette` is.

`semaphore_ui::theme::Sem` is the GPUI global that holds the theme in use. `theme::apply` replaces
it and redraws every window, so a change in Appearance shows at once, with no restart.

- `sem.roles` is the derived `Palette`, packed `0xRRGGBBAA`.
- `sem.role` is the same 16 roles as GPUI colours. Screens read these, and the tokens in
  `semaphore_design::lounge`.

A state is a role at a `state.*` alpha (`STATE_HOVER`, `STATE_PRESSED`, `STATE_HOVER_ON_FILL`,
`STATE_PRESSED_ON_FILL` in `semaphore_design::lounge`), drawn over whatever is underneath. An
opaque state over a role, such as the primary button's hover, is `text` mixed into the fill at
`state.hoverOnFill`. There are no MUI-shaped names on `Sem`: the last ones went with the last
unconverted screen (epic #848, B19).

## Where the theme comes from

| When | Theme |
|---|---|
| First start, signed out | the design default: `#8e75ff`, dark, minimal |
| Later starts, before the server answers | the last one shown (`settings.json` `theme`, `ThemeInput::name`) |
| Signed in | the server's appearance settings: `baseColor`, `themeMode`, `intensity`; with `matchSystem` on, the operating system's light or dark setting instead of `themeMode` (followed live). On Linux that comes from the Settings portal; without one (a bare Hyprland or sway), or with no preference set, it is dark |
| Signed in to a server below v0.11.0 | it stores no `baseColor` or `matchSystem`: the tab offers the accents' colours only and no "Match system", and a pick sends the base with its nearest `accentColor`, which that server keeps |

`ThemeInput::name` is `<mode>-<intensity>-<rrggbb>`, for example `dark-minimal-8e75ff`. `parse`
also reads the old `<mode>-<accent>-<intensity>` names (`dark-teal-minimal`), with that accent's
primary as the base, as the server migrated accents to base colours. Old `settings.json` files and
screenshot steps keep working.

## Fonts and icons

The fonts are the design system's, from `design/fonts`: the Figtree and Figtree Italic variable
faces, and Bricolage Grotesque's. GPUI picks the weights the text styles use (400, 500, 600, 700)
from the weight axis, and text in scripts the files do not cover falls back to the system's fonts.

`UiAssets` serves two sets: the design system's Lucide set (`semaphore_design::LoungeIcon`, under
`lounge/`, from `design/icons/icons.json`), which converted screens use, and the old MUI set
(`semaphore_design::Icon`, under `mui/`). The MUI set stays because the shared 65-icon Lucide set
has no equivalent for controls the desktop still draws (pause, skip, timers, upload, save), so
retiring it means extending `design/icons/icons.json` for both clients first.

## Reviewing a theme change

`native/scripts/ui-review.sh` renders every story on the base and the head. The `theme-roles` story
shows the derived roles, with their hex values, for four bases in both modes and all intensities.
Those values must equal `design/vectors/colour.json` and the web's `derivePalette` for the same
input. Anything in a story that stays the same colour when the base changes (say, teal on a red
base) is a hard-coded colour, not a theme colour.
