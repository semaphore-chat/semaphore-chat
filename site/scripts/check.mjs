// Fails the build output on: broken internal links and anchors, missing or repeated titles and
// descriptions, anything loaded from another domain, inline scripts or styles that the
// Content-Security-Policy would block, pages whose text needs JavaScript, and the search-engine
// rules (noindex, robots.txt, headers and sitemap) for the public or private build.
import { readdirSync, readFileSync, existsSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { parse } from 'node-html-parser';

const root = process.argv[2] ?? 'dist';
const SITE = 'https://semaphorechat.app';
const isPublic = process.env.SITE_PUBLIC === '1';
const errors = [];
const walk = (dir) => readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(join(dir, e.name)) : [join(dir, e.name)]));
const files = walk(root);
const pages = new Map(files.filter((f) => f.endsWith('.html')).map((f) => {
  const address = `/${relative(root, f)}`.replace(/\.html$/, '').replace(/^\/index$/, '/');
  return [address, parse(readFileSync(f, 'utf8'), { blockTextElements: { script: true, style: true } })];
}));
if (!pages.size) errors.push(`no pages in ${root}`);

const isFile = (path) => existsSync(join(root, path)) && statSync(join(root, path)).isFile();
const external = (url) => /^(https?:)?\/\//i.test(url);
/** A link or a loaded file on this site. */
function local(from, url, what) {
  const u = new URL(url, `${SITE}${from}`);
  if (u.origin !== SITE) return;
  const path = decodeURIComponent(u.pathname);
  const page = pages.get(path);
  if (!page && !isFile(path)) {
    // Videos are only there when the build was given SITE_VIDEO_DIR.
    errors.push(`${from}: broken ${what}: ${url}`);
  } else if (page && u.hash && !page.getElementById(u.hash.slice(1))) {
    errors.push(`${from}: no element for the anchor in ${url}`);
  }
}
/** A file the browser fetches: it must be ours, and it must exist. */
function resource(from, url, what) {
  if (!url || url.startsWith('data:')) return;
  if (external(url) && !url.startsWith(`${SITE}/`)) errors.push(`${from}: ${what} from another domain: ${url}`);
  else local(from, url, what);
}

const seen = { title: new Map(), description: new Map() };
for (const [address, page] of pages) {
  const title = page.querySelector('title')?.text.trim();
  const description = page.querySelector('meta[name=description]')?.getAttribute('content')?.trim();
  for (const [kind, value] of [['title', title], ['description', description]]) {
    if (!value) errors.push(`${address}: no ${kind}`);
    else if (seen[kind].has(value)) errors.push(`${address}: same ${kind} as ${seen[kind].get(value)}`);
    else seen[kind].set(value, address);
  }
  if (address !== '/404' && !page.querySelector('link[rel=canonical]')) errors.push(`${address}: no canonical address`);
  const robotsMeta = page.querySelector('meta[name=robots]')?.getAttribute('content')?.toLowerCase() ?? '';
  const noindex = /(^|[,\s])noindex($|[,\s])/.test(robotsMeta);
  if (isPublic && noindex && address !== '/404') errors.push(`${address}: has noindex in the public build`);
  if (!isPublic && !noindex) errors.push(`${address}: no noindex meta in the private build`);

  // <template> content is left out of the DOM by the parser: check its markup on its own
  const trees = [page, ...page.querySelectorAll('template').map((t) => parse(t.innerHTML))];
  for (const tree of trees) {
    for (const a of tree.querySelectorAll('a[href]')) {
      const href = a.getAttribute('href');
      if (!/^(mailto:|https?:\/\/)/.test(href) || href.startsWith(SITE)) local(address, href, 'link');
    }
    for (const [selector, attributes] of [
      ['img, source, video, audio, iframe, embed, track, input[type=image]', ['src', 'srcset', 'poster', 'data-src', 'data-poster']],
      ['script', ['src']],
      ['.rep', ['data-still', 'data-film']],
      ['link:not([rel=canonical])', ['href']],
      ['object', ['data']],
    ]) {
      for (const element of tree.querySelectorAll(selector)) {
        for (const name of attributes) {
          for (const url of (element.getAttribute(name) ?? '').split(',').map((s) => s.trim().split(/\s+/)[0])) resource(address, url, name);
        }
      }
    }
  }
  for (const s of page.querySelectorAll('script')) {
    if (!s.getAttribute('src') && s.getAttribute('type') !== 'application/ld+json') errors.push(`${address}: inline script (the CSP blocks it)`);
  }
  if (page.querySelector('style')) errors.push(`${address}: inline <style> (the CSP blocks it)`);

  // Text without JavaScript: it is all in the HTML, under a heading, with nothing drawn by a framework.
  if (page.querySelector('astro-island')) errors.push(`${address}: has an astro-island, so part of the page needs JavaScript`);
  const main = page.querySelector('main')?.clone();
  main?.querySelectorAll('script, template, footer, header').forEach((e) => e.remove());
  if (!main?.querySelector('h1, h2')) errors.push(`${address}: no heading in the HTML`);
  if ((main?.text.replace(/\s+/g, ' ').trim().length ?? 0) < 60) errors.push(`${address}: hardly any text in the HTML; does the page need JavaScript?`);
}

// Search engines: robots.txt, the noindex header and the sitemap follow SITE_PUBLIC.
const robots = isFile('robots.txt') ? readFileSync(join(root, 'robots.txt'), 'utf8') : '';
if (!robots) errors.push('no robots.txt');
else {
  if (!/^Allow:\s*\/\s*$/m.test(robots) || /^Disallow:\s*\//m.test(robots)) errors.push('robots.txt: must allow crawling');
  if (isPublic && !robots.includes(`Sitemap: ${SITE}/sitemap-index.xml`)) errors.push('robots.txt: no sitemap in the public build');
  if (!isPublic && /^Sitemap:/m.test(robots)) errors.push('robots.txt: sitemap in the private build');
}

const headerRules = [];
if (isFile('_headers')) {
  for (const line of readFileSync(join(root, '_headers'), 'utf8').split('\n')) {
    if (line.startsWith('/')) headerRules.push({ path: line.trim(), headers: {} });
    else if (headerRules.length && /^\s+\S+:/.test(line)) {
      const at = line.indexOf(':');
      headerRules.at(-1).headers[line.slice(0, at).trim().toLowerCase()] = line.slice(at + 1).trim();
    }
  }
} else errors.push('no _headers');
if (isPublic && headerRules.some((r) => r.headers['x-robots-tag'])) errors.push('_headers: X-Robots-Tag in the public build');
if (!isPublic && !headerRules.some((r) => r.path === '/*' && /noindex/i.test(r.headers['x-robots-tag'] ?? ''))) {
  errors.push('_headers: no X-Robots-Tag: noindex for /* in the private build');
}

const sitemaps = files.map((f) => relative(root, f)).filter((f) => /^sitemap[^/]*\.xml$/.test(f));
if (isPublic && !sitemaps.length) errors.push('no sitemap in the public build');
if (!isPublic && sitemaps.length) errors.push(`sitemap in the private build: ${sitemaps.join(', ')}`);

// Style sheets may only load our own files; scripts may not fetch from anywhere else.
for (const file of files.filter((f) => /\.(css|js)$/.test(f))) {
  const text = readFileSync(file, 'utf8');
  const name = `/${relative(root, file)}`;
  for (const [, url] of text.matchAll(/url\(\s*["']?([^"')]+)/g)) if (!url.startsWith('#') && !url.startsWith('${')) resource(name, url, 'url()');
  if (/@import\s+(url\()?["']?(https?:)?\/\//.test(text)) errors.push(`${name}: @import from another domain`);
  if (file.endsWith('.js') && /(fetch\(|new WebSocket|sendBeacon|XMLHttpRequest|import\()\s*[("'`]*\s*(https?|wss?):/.test(text)) errors.push(`${name}: a script reaches another domain`);
}

if (errors.length) {
  console.error(errors.join('\n'));
  console.error(`\n${errors.length} problem(s)`);
  process.exit(1);
}
console.log(`${pages.size} pages checked: links, titles, descriptions, other domains, noindex, robots.txt, headers, sitemap, text without JavaScript. All fine.`);
