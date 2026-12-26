import { defineConfig } from 'astro/config';
import sitemap from '@astrojs/sitemap';
import { copyFileSync, existsSync, mkdirSync, readdirSync } from 'node:fs';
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

export default defineConfig({
  site: 'https://semaphorechat.app',
  trailingSlash: 'never',
  // install.html is served at /install, features/chat.html at /features/chat
  build: { format: 'file', inlineStylesheets: 'never' },
  integrations: [sitemap({ filter: (page) => !page.endsWith('/404') }), videos()],
  vite: {
    // No inline scripts or data: URLs, so the Content-Security-Policy can stay strict.
    build: { assetsInlineLimit: 0 },
    resolve: {
      alias: { '@semaphore-chat/shared': fileURLToPath(new URL('./src/lib/shared.ts', import.meta.url)) },
    },
  },
});
