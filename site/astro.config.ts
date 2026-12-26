import { defineConfig } from 'astro/config';
import sitemap from '@astrojs/sitemap';
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

/** Copies the videos (not in git) from SITE_VIDEO_DIR into dist/video/. */
const videos = () => ({
  name: 'site-videos',
  hooks: {
    'astro:build:done': ({ dir }: { dir: URL }) => {
      const from = process.env.SITE_VIDEO_DIR;
      if (!from || !existsSync(from)) return;
      const to = fileURLToPath(new URL('video/', dir));
      mkdirSync(to, { recursive: true });
      for (const f of readdirSync(from)) if (/\.(mp4|webm)$/.test(f)) copyFileSync(`${from}/${f}`, to + f);
    },
  },
});

const PUBLIC = process.env.SITE_PUBLIC === '1';

/** Private builds ask crawlers not to index through a header, since robots.txt allows crawling. */
const headers = () => ({
  name: 'site-headers',
  hooks: {
    'astro:build:done': ({ dir }: { dir: URL }) => {
      if (PUBLIC) return;
      const file = fileURLToPath(new URL('_headers', dir));
      writeFileSync(file, readFileSync(file, 'utf8').replace(/^\/\*\n/m, '/*\n  X-Robots-Tag: noindex\n'));
    },
  },
});

export default defineConfig({
  site: 'https://semaphorechat.app',
  trailingSlash: 'never',
  // install.html is served at /install, features/chat.html at /features/chat
  build: { format: 'file', inlineStylesheets: 'never' },
  integrations: [...(PUBLIC ? [sitemap({ filter: (page) => !page.endsWith('/404') })] : []), videos(), headers()],
  vite: {
    // No inline scripts or data: URLs, so the Content-Security-Policy can stay strict.
    build: { assetsInlineLimit: 0 },
    resolve: {
      alias: { '@semaphore-chat/shared': fileURLToPath(new URL('./src/lib/shared.ts', import.meta.url)) },
    },
  },
});
