---
hide:
  - navigation
---

# Semaphore Chat

**Self-hosted voice and text chat.**

Semaphore Chat is an open-source chat app you run yourself: text, voice, video, screen sharing and replay clips. Use the [native apps for Windows, Linux and Android](installation/desktop-app.md) or the web app.

[![The desktop app on a community channel, with the Android app beside it.](https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/native/hero.webp){ .no-lightbox loading=lazy }](tour.md)

[:material-play-circle: Take the tour](tour.md){ .md-button .md-button--primary }

---

## Features

- **Native apps**: [Windows, Linux and Android](installation/desktop-app.md), with notifications, automatic updates and, on the desktop, a system tray
- **Messaging**: text channels with mentions, reactions, threads, read receipts and file attachments up to about 2 GB (1 GB by default)
- **Voice and video**: powered by [LiveKit](https://livekit.io/), with screen sharing and system audio from the desktop app
- **Soundboard and entrance sounds**: play a community's sounds to everyone in the call. In the browser and the desktop app you can also pick one that plays when you join a voice channel (community menu, **Entrance sound**); it lasts up to 6 seconds, and each listener can switch entrance sounds off in **Settings > Voice & video**
- **Replay clips**: the server keeps a rolling recording of a screen share when the person sharing turns it on; clip the last 1 to 10 minutes, trim it, then post it or save it to your library. See [Replay Buffer](architecture/replay-buffer.md)
- **Communities**: text and voice channels, private channels, direct messages and group DMs
- **Themes**: 33 named themes and your own colors on web, desktop and Android
- **Sign-in**: accounts on your server, or [your own OpenID Connect provider](installation/sign-in-provider.md)
- **Administration**: roles with granular permissions, bans, timeouts, moderation logs and storage quotas
- **iPhone and iPad**: the web app, [added to the Home Screen](installation/desktop-app.md#iphone-and-ipad), with push notifications
- **Self-hosted**: run it with [Docker Compose](installation/docker-compose.md) or [Kubernetes](installation/kubernetes.md)

Messages, files and calls are encrypted in transit when you serve over HTTPS. They are **not end-to-end encrypted**: see [Privacy](privacy.md).

---

## Quick links

<div class="grid cards" markdown>

- :material-rocket-launch: **[Installation](installation/docker-compose.md)**

    Get Semaphore Chat running with Docker Compose — from first launch to production.

- :material-cog: **[Configuration](installation/configuration.md)**

    Environment variables reference for backend and frontend.

- :material-ship-wheel: **[Kubernetes](installation/kubernetes.md)**

    Deploy Semaphore Chat to a Kubernetes cluster with the official Helm chart.

- :material-monitor-arrow-down: **[Desktop and Android apps](installation/desktop-app.md)**

    Download the app for Windows, Linux or Android.

- :material-account-group: **[Contributing](contributing/index.md)**

    Help improve Semaphore Chat — bug reports, features, and code contributions.

</div>

---

## Tech stack

| Layer | Technology |
|-------|-----------|
| Backend | [NestJS](https://nestjs.com/) (TypeScript) |
| Frontend | [React 19](https://react.dev/) + [Vite](https://vitejs.dev/) + [Material UI](https://mui.com/) |
| Database | [PostgreSQL](https://www.postgresql.org/) with [Prisma ORM](https://www.prisma.io/) |
| Real-time | [Socket.IO](https://socket.io/) with Redis adapter |
| Voice/Video | [LiveKit](https://livekit.io/) |
| State | [TanStack Query v5](https://tanstack.com/query/latest) |
| Auth | JWT with [Passport.js](https://www.passportjs.org/) |
| Desktop | [Rust](https://www.rust-lang.org/) with [GPUI](https://www.gpui.rs/) |
| Android | [Jetpack Compose](https://developer.android.com/compose) on the same Rust core |

---

## License

Semaphore Chat is licensed under the [AGPL-3.0-only](license.md). It is free to use, including commercially, and you may charge for hosting it, as long as you follow the AGPL.

[Privacy](privacy.md) · [Code signing policy](code-signing-policy.md) · [Third-party notices](third-party-notices.md)
