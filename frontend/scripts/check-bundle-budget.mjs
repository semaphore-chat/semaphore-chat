#!/usr/bin/env node
/**
 * CI budget guard for PR-11 (bundle splitting: LiveKit/hls.js out of the
 * initial bundle).
 *
 * Run AFTER `pnpm run build`. Asserts against the built `dist/`:
 *
 *   (a) The entry chunk (the <script type="module"> vite injects into
 *       dist/index.html) contains no inlined LiveKit or hls.js source code.
 *
 *       A naive substring search for "livekit" is NOT enough — the entry
 *       chunk legitimately contains that substring today via unrelated app
 *       strings: REST paths ("/api/livekit/token"), generated SDK function
 *       names ("livekitControllerGetMyClips"), a debug global
 *       ("window.__livekit_room"), and the expected cross-chunk
 *       `import {...} from "./livekit-<hash>.js"` statement that lets the
 *       entry statically reference the split-out chunk. None of those are
 *       livekit's actual bundled source landing in the entry chunk.
 *
 *       Instead this scans for markers that only appear inside livekit-client
 *       / hls.js's own bundled implementation:
 *         - "livekit.SignalRequest" — a protobuf message type name from
 *           livekit-client's signaling protocol layer.
 *         - "levelController" — an internal hls.js HLS-level-selection class.
 *       Both were verified (2026-07) to appear in the livekit/hls chunks and
 *       nowhere else in the built output, including the entry chunk.
 *
 *   (b) The entry chunk's raw (uncompressed) size is <= BUDGET_BYTES, derived
 *       from the post-split measurement (1,275,014 bytes) + 20% headroom,
 *       rounded to a clean number. Update BUDGET_BYTES deliberately if the
 *       entry legitimately grows (new eager feature) — don't just bump it to
 *       silence a regression caused by an accidental eager import.
 *
 *   (b2) The eager total (the entry chunk plus every chunk index.html
 *       references with <link rel="modulepreload">, i.e. everything a page
 *       load fetches before the app runs) is <= EAGER_BUDGET_BYTES. Vite 8's
 *       Rolldown moves shared code out of the entry into small preloaded
 *       chunks, so the entry's size alone understates what loads up front.
 *
 *   (c) dist/index.html itself contains no <script src="...">/<link
 *       rel="modulepreload" href="..."> reference to the livekit chunk (found
 *       by the same "livekit.SignalRequest" marker, scanned across every file
 *       in dist/assets). (a)+(b) only prove the livekit chunk's CODE doesn't
 *       land inside the entry chunk — manualChunks physically isolates it by
 *       module id regardless of *how* eagerly the app reaches it (a dynamic
 *       import() gets the same chunk as a static import). This check catches
 *       the distinct regression where the chunk is still correctly split out,
 *       but something always-mounted (e.g. a top-level provider in shell/AppShell.tsx,
 *       or a hook/component statically reachable from it) statically imports
 *       a *value* from livekit-client, causing Vite to mark the chunk for
 *       eager <link rel="modulepreload"> fetch on every authenticated page
 *       load — see the PR-11 report, "Fix round 1" section, for the concrete
 *       leaks this caught (soundboardPlayer.ts, volumeStorage.ts,
 *       useReplayBuffer.ts, useSpeakingDetection.ts, voiceDiagnostics.ts,
 *       useLocalMediaState.ts all statically reachable from always-mounted
 *       providers/mobile screens despite the entry chunk itself being clean).
 *
 *   (d) The new design's shell stays out of the first page load. With the
 *       "new design" setting off (every user today), shell/lounge/LoungeRoot
 *       and the kit's fonts must never be requested. So none of: the marker
 *       string LoungeRoot exports ("semaphore-lounge-root"), the kit font
 *       names ("Bricolage Grotesque", "Figtree") may appear in the entry
 *       chunk, in a modulepreloaded chunk or in a stylesheet index.html links,
 *       and index.html must not reference a kit font file. Positively checked
 *       too: the marker must be found in some lazy chunk and the font names in
 *       some lazy stylesheet, or the check proves nothing.
 *
 *   (e) The new shell's call surface (shell/lounge/call/surface) is its own lazy
 *       chunk: found by the marker "lounge-call-surface", in exactly one asset
 *       that is not eager and is not the LoungeRoot chunk. And the new shell's
 *       chunk does not load the livekit-client chunk statically, directly or
 *       through any chunk it statically imports (the whole static import graph
 *       from LoungeRoot is walked; dynamic import() is a lazy boundary). Entering
 *       the Lounge must not fetch LiveKit; only the call surface or the classic
 *       call code may. Prints the sizes of the lounge chunks it found.
 *
 *   (f) The Lounge's sign-in screen (shell/loungeAuthChunk -> shell/lounge/auth/
 *       LoungeAuthRoot) is its own lazy chunk, apart from the signed-in shell's:
 *       the marker "semaphore-lounge-auth" appears in exactly one asset, that
 *       asset is not eager, and it is not the LoungeRoot chunk. Its static import
 *       graph (dynamic import() is a lazy boundary) contains neither the
 *       LoungeRoot chunk nor livekit-client: signing in must not preload the app
 *       shell or LiveKit. And index.html references no kit font file: the sign-in
 *       screen's kit theme keeps the kit's fonts out of the first load.
 *
 * Usage: pnpm run check:bundle-budget   (after pnpm run build)
 */
import { readFileSync, existsSync, readdirSync } from "node:fs";
import { join } from "node:path";

const DIST_DIR = join(process.cwd(), "dist");
const ASSETS_DIR = join(DIST_DIR, "assets");
const INDEX_HTML = join(DIST_DIR, "index.html");

// Measured entry size 785,676 bytes after the Vite 8 / Rolldown upgrade
// (2026-09; was 1,275,014 at PR-11 under Rollup). +20% headroom, rounded.
const BUDGET_BYTES = 945_000;

// Measured eager total (entry + modulepreloaded chunks) 1,499,888 bytes
// (2026-09, Vite 8). +20% headroom, rounded. See (b2) above.
const EAGER_BUDGET_BYTES = 1_800_000;

const FORBIDDEN_MARKERS = [
  { name: "livekit-client", marker: "livekit.SignalRequest" },
  { name: "hls.js", marker: "levelController" },
];

// The marker used to positively identify "this asset file IS the livekit
// chunk" for check (c) below. Reuses the same discriminating marker as (a)
// rather than a naming convention (e.g. `livekit-*.js`) so it keeps working
// even if manualChunks' output naming changes.
const LIVEKIT_CHUNK_MARKER = "livekit.SignalRequest";

function fail(message) {
  console.error(`\n[check-bundle-budget] FAIL: ${message}\n`);
  process.exit(1);
}

if (!existsSync(INDEX_HTML)) {
  fail(`${INDEX_HTML} not found — run \`pnpm run build\` first.`);
}

const indexHtml = readFileSync(INDEX_HTML, "utf-8");

// Entry chunk(s): the <script type="module" ... src="..."> tags Vite injects
// directly into index.html (as opposed to <link rel="modulepreload">, which
// point at eagerly-fetched-but-not-inlined dependency chunks).
//
// Attribute order on the <script> tag isn't guaranteed (Vite has emitted both
// `<script type="module" crossorigin src="...">` and other orderings across
// versions) — match the whole tag first, then pull `src` out of it, instead
// of assuming `type="module"` precedes `src=`.
const scriptTags = [...indexHtml.matchAll(/<script\b[^>]*>/g)].map((m) => m[0]);
const scriptSrcs = scriptTags
  .filter((tag) => /\btype="module"/.test(tag))
  .map((tag) => tag.match(/\bsrc="([^"]+)"/)?.[1])
  .filter((src) => !!src);

if (scriptSrcs.length === 0) {
  fail(`No <script type="module" src="..."> found in ${INDEX_HTML}.`);
}

let hadFailure = false;

for (const src of scriptSrcs) {
  // src is relative to index.html, e.g. "./assets/index-XXXX.js"
  const entryPath = join(DIST_DIR, src.replace(/^\.\//, ""));
  if (!existsSync(entryPath)) {
    fail(`Entry script referenced in index.html not found on disk: ${entryPath}`);
  }

  const contents = readFileSync(entryPath, "utf-8");
  const sizeBytes = Buffer.byteLength(contents, "utf-8");

  console.log(`[check-bundle-budget] Entry chunk: ${src} (${(sizeBytes / 1024).toFixed(1)} KB)`);

  for (const { name, marker } of FORBIDDEN_MARKERS) {
    if (contents.includes(marker)) {
      console.error(
        `[check-bundle-budget] Found ${name} marker "${marker}" inlined in entry chunk ${src}. ` +
          `${name} must stay behind a dynamic import()/manualChunks boundary — it must not ship in the initial bundle.`
      );
      hadFailure = true;
    }
  }

  if (sizeBytes > BUDGET_BYTES) {
    console.error(
      `[check-bundle-budget] Entry chunk ${src} is ${sizeBytes} bytes, over budget of ${BUDGET_BYTES} bytes ` +
        `(${(sizeBytes / 1024).toFixed(1)} KB > ${(BUDGET_BYTES / 1024).toFixed(1)} KB). ` +
        `If this growth is legitimate, update BUDGET_BYTES in scripts/check-bundle-budget.mjs deliberately.`
    );
    hadFailure = true;
  }
}

// --- (b2) eager total: entry + every modulepreloaded chunk ---
{
  const eagerRefs = new Set([
    ...scriptSrcs,
    ...[...indexHtml.matchAll(/<link\b[^>]*\brel="modulepreload"[^>]*\bhref="([^"]+)"/g)].map((m) => m[1]),
  ]);
  let eagerBytes = 0;
  for (const ref of eagerRefs) {
    const path = join(DIST_DIR, ref.replace(/^\.\//, ""));
    if (existsSync(path)) eagerBytes += Buffer.byteLength(readFileSync(path, "utf-8"), "utf-8");
  }
  console.log(
    `[check-bundle-budget] Eager total (entry + ${eagerRefs.size - scriptSrcs.length} preloaded chunks): ${(eagerBytes / 1024).toFixed(1)} KB`
  );
  if (eagerBytes > EAGER_BUDGET_BYTES) {
    console.error(
      `[check-bundle-budget] Eager total is ${eagerBytes} bytes, over budget of ${EAGER_BUDGET_BYTES} bytes ` +
        `(${(eagerBytes / 1024).toFixed(1)} KB > ${(EAGER_BUDGET_BYTES / 1024).toFixed(1)} KB). Something ` +
        `new loads on every page. If that's intended, update EAGER_BUDGET_BYTES deliberately.`
    );
    hadFailure = true;
  }
}

// --- (c) index.html must not eagerly reference the livekit chunk at all ---
//
// Find every asset dist/assets emits that IS the livekit chunk (by content,
// not filename pattern), then confirm none of index.html's <script src="...">
// or <link rel="modulepreload" href="..."> tags point at it. A dynamic
// import() elsewhere in the app (the join path, lazy voice components) is
// fine and expected — those never appear in index.html at all, only in
// asset-to-asset `import()` calls inside other chunks.
if (existsSync(ASSETS_DIR)) {
  const livekitChunkFiles = readdirSync(ASSETS_DIR)
    .filter((f) => f.endsWith(".js"))
    .filter((f) => readFileSync(join(ASSETS_DIR, f), "utf-8").includes(LIVEKIT_CHUNK_MARKER));

  if (livekitChunkFiles.length === 0) {
    fail(
      `Could not locate the livekit-client chunk in ${ASSETS_DIR} (no asset contains the ` +
        `"${LIVEKIT_CHUNK_MARKER}" marker). Either the build changed unexpectedly or this ` +
        `script's marker needs updating — this check can't validate anything without it.`
    );
  }

  const referencedAssets = [
    ...[...indexHtml.matchAll(/<script\b[^>]*\bsrc="([^"]+)"/g)].map((m) => m[1]),
    ...[...indexHtml.matchAll(/<link\b[^>]*\brel="modulepreload"[^>]*\bhref="([^"]+)"/g)].map((m) => m[1]),
  ].map((ref) => ref.replace(/^\.\//, "").replace(/^assets\//, ""));

  // Local to assertion (c) — must NOT be conflated with the overall
  // `hadFailure` flag, which may already be true from (a)/(b). Gating the
  // success print below on the overall flag would silently suppress it
  // whenever (a)/(b) failed, even though (c) itself passed — misleadingly
  // implying (c) wasn't checked.
  let hadEagerReferenceFailure = false;

  for (const chunkFile of livekitChunkFiles) {
    if (referencedAssets.includes(chunkFile)) {
      console.error(
        `[check-bundle-budget] dist/index.html references the livekit-client chunk ` +
          `(assets/${chunkFile}) via a <script>/<link rel="modulepreload"> tag. This means the ` +
          `browser eagerly fetches (and the module graph forces evaluation of) livekit-client on ` +
          `every authenticated page load — even for users who never open voice. This happens when ` +
          `an always-mounted module (a Layout.tsx-reachable provider/hook/component, or anything ` +
          `statically imported by mobile's MobileChatPanel/MobileScreenContainer, which is NOT ` +
          `behind a React.lazy() boundary) holds a runtime (non \`import type\`) reference to a ` +
          `livekit-client value (RoomEvent, Track, ConnectionQuality, ConnectionState, ` +
          `DisconnectReason, Room, ...). Fix: replace the runtime enum access with the typed string ` +
          `constants in features/voice/livekitEvents.ts and convert the import to \`import type\`.`
      );
      hadEagerReferenceFailure = true;
      hadFailure = true;
    }
  }

  if (!hadEagerReferenceFailure) {
    console.log(
      `[check-bundle-budget] livekit-client chunk (assets/${livekitChunkFiles[0]}) is not referenced by index.html — good.`
    );
  }
}

// --- (d) the new design's shell and the kit fonts are not in the first load ---
{
  const LOUNGE_MARKER = "semaphore-lounge-root";
  const KIT_FONT_NAMES = ["Bricolage Grotesque", "Figtree"];
  const KIT_FONT_FILE = /(bricolage-grotesque|figtree)[^"']*\.woff2?/i;

  const strip = (ref) => ref.replace(/^\.?\//, "");
  const eagerScripts = new Set([
    ...scriptSrcs,
    ...[...indexHtml.matchAll(/<link\b[^>]*\brel="modulepreload"[^>]*\bhref="([^"]+)"/g)].map((m) => m[1]),
  ].map(strip));
  const eagerStyles = new Set(
    [...indexHtml.matchAll(/<link\b[^>]*\brel="stylesheet"[^>]*\bhref="([^"]+)"/g)].map((m) => strip(m[1])),
  );

  let hadLoungeFailure = false;
  const report = (message) => {
    console.error(`[check-bundle-budget] ${message}`);
    hadLoungeFailure = true;
    hadFailure = true;
  };

  for (const ref of eagerScripts) {
    const path = join(DIST_DIR, ref);
    if (!existsSync(path)) continue;
    const contents = readFileSync(path, "utf-8");
    if (contents.includes(LOUNGE_MARKER)) {
      report(
        `${ref} (loaded on every page) contains "${LOUNGE_MARKER}": shell/lounge/LoungeRoot is in the first ` +
          `load. Only shell/loungeRootChunk.ts may import it, through import().`
      );
    }
    for (const font of KIT_FONT_NAMES) {
      if (contents.includes(font)) {
        report(
          `${ref} (loaded on every page) names the kit font "${font}": something eager imports the kit ` +
            `(src/kit or theme/generated/tokens). Only shell/lounge/** may import the kit.`
        );
      }
    }
  }
  for (const ref of eagerStyles) {
    const path = join(DIST_DIR, ref);
    if (!existsSync(path)) continue;
    const contents = readFileSync(path, "utf-8");
    for (const font of KIT_FONT_NAMES) {
      if (contents.includes(font)) {
        report(`${ref} (linked from index.html) declares the kit font "${font}": the kit fonts load on every page.`);
      }
    }
  }
  if (KIT_FONT_FILE.test(indexHtml)) {
    report(`dist/index.html references a kit font file (${indexHtml.match(KIT_FONT_FILE)[0]}).`);
  }

  // Positive checks: without these the scans above could pass on a build that has no new shell at all.
  const assetFiles = existsSync(ASSETS_DIR) ? readdirSync(ASSETS_DIR) : [];
  const loungeChunks = assetFiles
    .filter((f) => f.endsWith(".js"))
    .filter((f) => readFileSync(join(ASSETS_DIR, f), "utf-8").includes(LOUNGE_MARKER));
  const fontStyles = assetFiles
    .filter((f) => f.endsWith(".css"))
    .filter((f) => KIT_FONT_NAMES.every((font) => readFileSync(join(ASSETS_DIR, f), "utf-8").includes(font)));
  if (loungeChunks.length === 0) {
    report(`No asset contains "${LOUNGE_MARKER}": the new shell's chunk was not found, so (d) cannot be checked.`);
  }
  if (fontStyles.length === 0) {
    report(`No stylesheet declares the kit fonts: the new shell's font CSS was not found, so (d) cannot be checked.`);
  }

  if (!hadLoungeFailure) {
    console.log(
      `[check-bundle-budget] New design shell (assets/${loungeChunks.join(", ")}) and kit fonts ` +
        `(assets/${fontStyles.join(", ")}) are lazy: not in the entry, a preloaded chunk or an index.html stylesheet — good.`
    );
  }
}

// --- (e) the call surface is its own lazy chunk; the new shell does not pull LiveKit in statically ---
{
  const LOUNGE_MARKER = "semaphore-lounge-root";
  const SURFACE_MARKER = "lounge-call-surface";
  const strip = (ref) => ref.replace(/^\.?\//, "");
  const eager = new Set([
    ...scriptSrcs,
    ...[...indexHtml.matchAll(/<link\b[^>]*\brel="modulepreload"[^>]*\bhref="([^"]+)"/g)].map((m) => m[1]),
  ].map((ref) => strip(ref).replace(/^assets\//, "")));
  const js = (existsSync(ASSETS_DIR) ? readdirSync(ASSETS_DIR) : []).filter((f) => f.endsWith(".js"));
  const read = (f) => readFileSync(join(ASSETS_DIR, f), "utf-8");
  const surface = js.filter((f) => read(f).includes(SURFACE_MARKER));
  const root = js.filter((f) => read(f).includes(LOUNGE_MARKER));
  const livekit = js.filter((f) => read(f).includes(LIVEKIT_CHUNK_MARKER));
  const kb = (f) => `${(read(f).length / 1024).toFixed(1)} KB`;
  let ok = true;
  const report = (message) => {
    console.error(`[check-bundle-budget] ${message}`);
    ok = false;
    hadFailure = true;
  };
  if (surface.length !== 1) {
    report(`Expected the call surface ("${SURFACE_MARKER}") in exactly one chunk, found ${surface.length}: ${surface.join(", ")}.`);
  } else {
    if (eager.has(surface[0])) report(`The call surface chunk assets/${surface[0]} is loaded on every page.`);
    if (root.includes(surface[0])) report(`The call surface is inside the new shell's chunk (assets/${surface[0]}): it must be its own lazy chunk.`);
  }
  // Every chunk the new shell's chunk loads with it: its static imports, theirs, and so on (a dynamic
  // `import("./x.js")` is a lazy boundary and is not followed). LiveKit must not be among them, directly or
  // through a shared chunk.
  const STATIC_IMPORT = /(?:\bfrom|\bimport)\s*["']\.\/([^"']+\.js)["']/g;
  for (const f of root) {
    const via = new Map([[f, null]]);
    const queue = [f];
    while (queue.length > 0) {
      const at = queue.shift();
      for (const [, next] of read(at).matchAll(STATIC_IMPORT)) {
        if (via.has(next) || !js.includes(next)) continue;
        via.set(next, at);
        queue.push(next);
      }
    }
    for (const lk of livekit) {
      if (!via.has(lk)) continue;
      const path = [];
      for (let at = lk; at !== null; at = via.get(at)) path.unshift(`assets/${at}`);
      report(`The new shell's chunk loads the livekit-client chunk statically: ${path.join(" → ")}.`);
    }
    if (ok) {
      console.log(`[check-bundle-budget] assets/${f} loads ${via.size - 1} chunks statically; none is livekit-client.`);
    }
  }
  if (ok) {
    console.log(
      `[check-bundle-budget] Call surface is its own lazy chunk (assets/${surface[0]}, ${kb(surface[0])}); ` +
        `new shell ${root.map((f) => `assets/${f} (${kb(f)})`).join(", ")} does not import LiveKit statically — good.`
    );
  }
}

// --- (f) the Lounge's sign-in chunk is its own lazy chunk, apart from the signed-in shell ---
{
  const AUTH_MARKER = "semaphore-lounge-auth";
  const LOUNGE_MARKER = "semaphore-lounge-root";
  const KIT_FONT_FILE = /(bricolage-grotesque|figtree)[^"']*\.woff2?/i;
  const strip = (ref) => ref.replace(/^\.?\//, "");
  const eager = new Set(
    [
      ...scriptSrcs,
      ...[...indexHtml.matchAll(/<link\b[^>]*\brel="modulepreload"[^>]*\bhref="([^"]+)"/g)].map((m) => m[1]),
    ].map((ref) => strip(ref).replace(/^assets\//, "")),
  );
  const js = (existsSync(ASSETS_DIR) ? readdirSync(ASSETS_DIR) : []).filter((f) => f.endsWith(".js"));
  const read = (f) => readFileSync(join(ASSETS_DIR, f), "utf-8");
  const auth = js.filter((f) => read(f).includes(AUTH_MARKER));
  const root = js.filter((f) => read(f).includes(LOUNGE_MARKER));
  const livekit = js.filter((f) => read(f).includes(LIVEKIT_CHUNK_MARKER));
  const kb = (f) => `${(read(f).length / 1024).toFixed(1)} KB`;
  let ok = true;
  const report = (message) => {
    console.error(`[check-bundle-budget] ${message}`);
    ok = false;
    hadFailure = true;
  };

  if (auth.length !== 1) {
    report(
      `Expected the Lounge sign-in screen ("${AUTH_MARKER}") in exactly one chunk, found ${auth.length}: ` +
        `${auth.join(", ") || "none"}. It is reached only through shell/loungeAuthChunk.ts's import().`
    );
  } else {
    if (eager.has(auth[0])) {
      report(`The Lounge sign-in chunk assets/${auth[0]} is loaded on every page: signing in must be lazy.`);
    }
    if (root.includes(auth[0])) {
      report(
        `The Lounge sign-in screen is inside the signed-in shell's chunk (assets/${auth[0]}): ` +
          `it must be its own lazy chunk, and the shell must not load on /login.`
      );
    }
    // Every chunk the sign-in chunk loads with it: its static imports, theirs, and so on (a dynamic
    // `import("./x.js")` is a lazy boundary and is not followed).
    const STATIC_IMPORT = /(?:\bfrom|\bimport)\s*["']\.\/([^"']+\.js)["']/g;
    const via = new Map([[auth[0], null]]);
    const queue = [auth[0]];
    while (queue.length > 0) {
      const at = queue.shift();
      for (const [, next] of read(at).matchAll(STATIC_IMPORT)) {
        if (via.has(next) || !js.includes(next)) continue;
        via.set(next, at);
        queue.push(next);
      }
    }
    for (const target of [...livekit, ...root]) {
      if (target === auth[0] || !via.has(target)) continue;
      const path = [];
      for (let at = target; at !== null; at = via.get(at)) path.unshift(`assets/${at}`);
      const what = livekit.includes(target) ? "the livekit-client chunk" : "the signed-in shell's chunk";
      report(`The Lounge sign-in chunk loads ${what} statically: ${path.join(" → ")}.`);
    }
    if (ok) {
      console.log(
        `[check-bundle-budget] Lounge sign-in chunk assets/${auth[0]} (${kb(auth[0])}) is lazy and ` +
          `loads ${via.size - 1} chunks statically; none is the signed-in shell or livekit-client — good.`
      );
    }
  }

  if (KIT_FONT_FILE.test(indexHtml)) {
    report(`dist/index.html references a kit font file (${indexHtml.match(KIT_FONT_FILE)[0]}).`);
  } else if (ok) {
    console.log("[check-bundle-budget] index.html references no kit font file — good.");
  }
}

if (hadFailure) {
  fail("Bundle budget check failed — see errors above.");
}

console.log("[check-bundle-budget] PASS — entry chunk and eager total are within budget and free of livekit/hls code, livekit is not eagerly fetched, and the new design shell and kit fonts stay lazy.");
