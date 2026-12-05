# Branding: the app icon's one source

Every icon in the repository is rendered from this folder: the web app, the PWA, Electron, and the
native desktop and Android clients. Nothing else is hand-edited, and CI fails if a rendered file
no longer matches this folder (`.github/workflows/brand-assets.yml`).

## To change the icon

1. Replace `mark.svg` (and, if you want them, the optional files below).
2. Run `scripts/brand-assets.sh` from the repository root. It needs Docker and nothing else.
3. Look at the results (see "What gets rendered"), then commit `branding/` and every changed file
   together.

`scripts/brand-assets.sh --check` renders in memory and lists any file that differs, without
writing anything. That is what CI runs.

## The files

| File | Required | What it is |
|---|---|---|
| `mark.svg` | yes | The icon: the mark on a **transparent square canvas**, padding included. Any SVG librsvg can draw (paths, gradients, groups). Its colours are used as drawn. |
| `brand.json` | yes | `background`: the brand background (`#RRGGBB`) behind the mark on maskable, adaptive, shortcut and splash images. `accent`: the colour Android tints its notification icon with. |
| `small.svg` | no | A simplified mark for 32 px and below (favicons, small Windows and Linux sizes), when the full one turns to mush there. Same canvas rules as `mark.svg`. |
| `mark-mono.svg` | no | The silhouette for Android's themed (monochrome) icon and status-bar icon. Only its alpha is used; it is drawn white. Without it, `mark.svg`'s alpha is used. |
| `background.svg` | no | A background picture instead of the flat `background` colour, drawn to cover each target. |
| `Dockerfile` | — | The pinned image the script runs in (librsvg, Pillow). Pinned so every machine renders the same bytes. |
| `generate.py` | — | The renderer: every output path, size and ratio is listed in `assets()`. |

`mark.svg` today is the S, traced once (potrace) from the original 2000 px artwork.

## Sizes and safe zones

The mark's canvas is "the icon". Each target draws the whole canvas at a fixed share of its own
size, so **the padding inside `mark.svg` is the padding everywhere**. Draw it for the plain case:

- **Plain icons** (Windows `.ico`, macOS `.icns`, Linux hicolor, favicons, the desktop tray, PWA
  `any` icons, Apple touch icon): the canvas fills the image. Keep the mark at about 85 to 90 % of
  the canvas, centred. Today's S is about 83 % tall.
- **Android adaptive icon** (launcher, Settings, Android 12+ splash): a 108 dp canvas, of which
  the launcher shows at most the centre 72 dp, and only a **66 dp circle** is guaranteed to
  survive every mask shape. The script draws the canvas at 60 dp in the middle, so a mark that
  stays inside the circle inscribed in its canvas survives every mask (the canvas's corners do
  not). The background layer is `brand.json`'s `background`.
- **Android monochrome and status-bar icons**: a flat silhouette. The system ignores colour and
  tints it. The status-bar icon is 24 dp. Keep about 2 dp clear at the edges (the canvas's padding
  does it) and avoid detail thinner than about 2 dp.
- **PWA maskable icons**: the W3C safe zone is the centre circle of 80 % of the diameter. The
  canvas is drawn at 80 % on the background.
- **Windows** shows the icon down to 16 px (title bar, notification area, Explorer's details view)
  and 20/24/40 px at other display scales. Check `mark.svg` at 16 px: strokes under about 1/16 of
  the canvas disappear. If it fails, add a `small.svg`.
- **iOS splash screens**: the canvas at 25 % of the screen's width, on the background.

## What gets rendered

| Where | Files |
|---|---|
| Native desktop | `native/crates/semaphore-platform-desktop/assets/icon.png` (512 px: tray, Linux window, notifications) |
| Linux packages | `native/packaging/linux/icons/<size>.png` (hicolor 16 to 512) |
| Windows | `native/packaging/windows/semaphore-chat.ico` (16/20/24/32/40/48/64/256): the exe's embedded icon (`semaphore-app/build.rs`) and the NSIS installer's |
| Android | `native/android/app/src/main/res/mipmap-*/ic_launcher_{foreground,monochrome}.png`, `mipmap-anydpi-v26/ic_launcher{,_round}.xml`, `drawable-*/ic_stat_semaphore.png`, `values/brand_colors.xml` |
| Electron | `frontend/build/icon.{png,ico,icns}` |
| Web app and PWA | `frontend/public/`: `favicon.ico`, `favicon-{16x16,32x32}.png`, `apple-touch-icon.png`, `pwa-{192x192,512x512}{,-maskable}.png`, `shortcut-*-96.png`, `apple-splash-*.png`, `Semaphore S.png` (2000 px) |

To look at the Android results on a device or emulator, build with `native/scripts/android.sh`.
