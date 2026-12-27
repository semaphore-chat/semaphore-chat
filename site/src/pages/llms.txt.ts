import type { APIRoute } from 'astro';
import { PAGES } from '../data/pages';
import { DOCS, GH } from '../data/links';

export const GET: APIRoute = ({ site }) => {
  const pages = Object.entries(PAGES)
    .filter(([key]) => key !== 'missing')
    .map(([, p]) => `- [${p.title}](${new URL(p.href, site)}): ${p.description}`)
    .join('\n');
  return new Response(`# Semaphore Chat

> A free, self-hosted alternative to Discord: chat, voice and screen sharing on a server you run.

- License: AGPL-3.0
- Apps: Windows, Linux, Android, and a web app (iPhone and iPad use the web app)
- Current version: 0.18.0
- Server: Docker Compose, or a Helm chart for Kubernetes
- Screen sharing: up to 4K 60 from the desktop app, 1080p60 from a browser
- Text messages are readable by whoever runs the server. Calls and messages are encrypted on the way to the server, not end to end.
- Servers do not connect to each other or to Discord, and there is no import.

## Pages

${pages}

## Elsewhere

- [Documentation](${DOCS})
- [Source code](${GH})
- [Releases](${GH}/releases)
`);
};
