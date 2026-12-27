# The website (semaphorechat.app)

Plain static files, built with [Astro](https://astro.build). Its own package with its own lock
file: it is not part of the pnpm workspace. It is **not deployed yet**.

The app's colors and icons come straight from the repository (`shared/src/theme/`,
`frontend/src/theme/`, `design/icons/`), so the container mounts the repository root.

## Commands (node runs in Docker, never on the host)

Run from the repository root:

```bash
PORTS=()
site() { docker run --rm --user "$(id -u):$(id -g)" -e HOME=/tmp -e ASTRO_TELEMETRY_DISABLED=1 \
  -e SITE_PUBLIC -e SITE_VIDEO_DIR=${VIDEOS:+/video} ${VIDEOS:+-v "$VIDEOS:/video:ro"} \
  -v "$PWD:/repo" -w /repo/site "${PORTS[@]}" node:24-alpine "$@"; }

site npm ci              # install from the lock file
site npm run check       # types
site npm run build       # into site/dist/
site npm run check:site  # links, titles, descriptions, other domains, text without JavaScript
site npm run smoke       # every page in Chrome (needs Chrome and playwright-core)
PORTS=(-p 4321:4321); site npm run serve   # dist/ with its headers on http://localhost:4321
```

## Not public yet

By default every page carries a `noindex` meta tag, `dist/_headers` sends `X-Robots-Tag: noindex`
for `/*`, and there is no sitemap. `robots.txt` still allows crawling so search engines read the
`noindex` tag. **To launch, build with `SITE_PUBLIC=1`**: pages lose `noindex`, the header and
sitemap rules change to the public ones (`robots.txt` links the sitemap and the sitemap is
written). Go through `CLAIMS.md` ("Open before launch") first.

## Videos

The videos (about 22 MB) are not in git. Give the build a folder that holds `shooter.mp4`,
`shooter.webm`, `shooter-clip.mp4`, and `kart` and `cave` as `.mp4` and `.webm` (`VIDEOS=/path/to/folder` with the function above, or
`SITE_VIDEO_DIR`); they are copied to `dist/video/`. Without them the site shows stills, and the
trim dialog is a picture of itself. CI builds without them.

## Hosting

`wrangler.jsonc` and `public/_headers` are for Cloudflare's static hosting: clean addresses, the
404 page, a strict Content-Security-Policy (nothing from other domains, no inline scripts or
style elements) and cache rules. No account is set up.

## Where things are

| | |
|---|---|
| `src/pages/` | One file per page |
| `src/components/Frame.astro` | What surrounds every page: sidebar, header, footer, phone bar |
| `src/components/` | The demos (call, trim dialog, soundboard, share dialog, appearance) and small parts |
| `src/scripts/` | What the demos do in the browser. All text and links work without it |
| `src/styles/` | The preview's styles |
| `src/data/` | Addresses, titles and descriptions, the timeline |
| `src/pics/` | Pictures; who made the borrowed ones is in `src/pics/credits.json` (also the credits page) and `src/pics/CREDITS.md` |

A statement about what the app can do has a line in `CLAIMS.md`. Parts that show the app keep the
app's UX: no control the app doesn't have.
