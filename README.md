[![License: AGPL v3 + Commercial](https://img.shields.io/badge/license-AGPL%20v3%20%2F%20Commercial-blue)](LICENSE.md)
[![Backend Coverage](https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/badges/backend-coverage.svg)](https://github.com/semaphore-chat/semaphore-chat/actions/workflows/backend-tests.yml)
[![Frontend Coverage](https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/badges/frontend-coverage.svg)](https://github.com/semaphore-chat/semaphore-chat/actions/workflows/frontend-tests.yml)
[![Docs](https://img.shields.io/badge/docs-docs.semaphorechat.app-blue)](https://docs.semaphorechat.app)

# Semaphore Chat

> **This is `electron-classic`: the source of the old Electron desktop app, frozen at the old design.** It gets fixes and security updates only. Everything else, the web app and the native apps included, is developed on [`main`](https://github.com/semaphore-chat/semaphore-chat). Releases build the Electron app from here (`ELECTRON_SOURCE_REF` in `main`'s `release.yml`).

Semaphore Chat is a self-hosted, free, open-source communication platform that provides real-time messaging, voice and video calls, screen sharing with audio and replay capture, and community management out of the box. Run it in your browser, with the native apps for Windows, Linux and Android, or on any phone as a PWA with push notification support.

> **Beta Software** — Semaphore Chat is under active development. Expect bugs and occasional breaking changes. If you find a bug please report it as an issue!

<p align="center">
  <a href="https://docs.semaphorechat.app/tour/">
    <picture>
      <source srcset="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/video/hero.webp" type="image/webp">
      <img src="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/video/hero.gif" width="960" alt="Semaphore Chat in action: a message is typed and sent in a community channel, a reaction is added, a thread opens, and then a voice channel shows people talking.">
    </picture>
  </a>
  <br>
  <sub><a href="https://docs.semaphorechat.app/tour/">Take the full tour →</a></sub>
</p>

<table>
  <tr>
    <td width="33%" align="center" valign="top">
      <a href="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/screenshots/chat-desktop.webp"><img src="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/screenshots/chat-desktop.webp" alt="A community channel on desktop with a game screenshot, emoji reactions, an animated GIF and the member list."></a>
      <br><sub>Channels with images, GIFs and reactions</sub>
    </td>
    <td width="33%" align="center" valign="top">
      <a href="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/screenshots/thread-desktop.webp"><img src="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/screenshots/thread-desktop.webp" alt="A thread with five replies open beside the channel."></a>
      <br><sub>Threads for side conversations</sub>
    </td>
    <td width="33%" align="center" valign="top">
      <a href="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/screenshots/voice-desktop.webp"><img src="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/screenshots/voice-desktop.webp" alt="A voice channel with three participants, two of them highlighted as speaking, and the voice controls bar."></a>
      <br><sub>Drop-in voice with speaking indicators</sub>
    </td>
  </tr>
  <tr>
    <td width="33%" align="center" valign="top">
      <a href="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/screenshots/dms-desktop.webp"><img src="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/screenshots/dms-desktop.webp" alt="A direct message with the conversation list showing unread badges."></a>
      <br><sub>Direct messages and group DMs</sub>
    </td>
    <td width="33%" align="center" valign="top">
      <a href="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/screenshots/community-roles-desktop.webp"><img src="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/screenshots/community-roles-desktop.webp" alt="Community settings listing the roles, with their member and permission counts."></a>
      <br><sub>Communities with roles and permissions</sub>
    </td>
    <td width="33%" align="center" valign="top">
      <a href="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/screenshots/chat-light-desktop.webp"><img src="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/screenshots/chat-light-desktop.webp" alt="A product team's channel in the light theme, with a link preview and a code block."></a>
      <br><sub>Light and dark themes, twelve accents</sub>
    </td>
  </tr>
</table>

## Features

- **Messaging** — Real-time text channels with mentions, reactions, threads, file attachments, and read receipts
- **Voice & Video** — LiveKit-powered calls with screen sharing, including system audio capture on the desktop app
- **Uncapped Screen Share & Voice** — Screen share at the resolution and frame rate you pick, up to 4K at 60 fps (about 9 Mbps at 1080p60, 25 Mbps at 4K60), with lower layers for viewers on weaker connections; high-bitrate Opus voice (96 kbps by default, up to 128 kbps). No paid tier. See [Voice & Screen Share Quality](https://docs.semaphorechat.app/architecture/voice-video-quality/)
- **Replay Capture** — Continuously buffers screen share sessions so you can retroactively clip the last 1-10 minutes. Trim to the exact clip, then share to a channel or save to your personal clip library
- **Desktop and Android Apps** — Native apps for Windows, Linux and Android with notifications and automatic updates, and system tray integration on the desktop
- **Communities** — Servers with text and voice channels, private channels, direct messages, and group DMs with file attachments
- **Administration** — Role-based access control with granular permissions, community bans and timeouts, moderation logs, and per-user storage quotas
- **Mobile-Friendly** — Responsive UI with swipe navigation, mobile-optimized panels, PWA support for install-to-homescreen, and push notifications
- **Self-Hosted** — Run on your own infrastructure with Docker Compose or Kubernetes. Your data stays yours and you can choose the data upload limits for your users

## Architecture

```mermaid
graph LR
    Client[Browser] --> Proxy[Reverse Proxy<br/>nginx / Caddy]
    Proxy -->|/| Frontend[Frontend<br/>React + Nginx<br/>:5173]
    Proxy -->|/api, /socket.io| Backend[Backend<br/>NestJS<br/>:3000]
    Backend --> PostgreSQL[(PostgreSQL<br/>:5432)]
    Backend --> Redis[(Redis<br/>:6379)]
    Backend --> LiveKit[LiveKit Server]
```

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

## Quickstart

Docker Compose setup. For Kubernetes deployment with Helm, see the [full docs](https://docs.semaphorechat.app/installation/kubernetes/).

### 1. Pick your setup

<details open>
<summary><strong>With Caddy</strong> — automatic HTTPS</summary>

#### docker-compose.yml

```yaml
services:
  caddy:
    image: caddy:2.11
    restart: unless-stopped
    ports:
      - "443:443"
      - "80:80"
    environment:
      HOST: ${HOST:?Set HOST in .env}
    volumes:
      - ./Caddyfile:/etc/caddy/Caddyfile:ro
      - caddy_data:/data
      - caddy_config:/config
    depends_on:
      - frontend
      - backend
      - livekit

  backend:
    image: ghcr.io/semaphore-chat/semaphore-chat-backend:latest
    restart: unless-stopped
    environment:
      DATABASE_URL: postgresql://semaphore:${POSTGRES_PASSWORD:?Set POSTGRES_PASSWORD in .env}@postgres:5432/semaphore
      REDIS_HOST: redis
      REDIS_PASSWORD: ${REDIS_PASSWORD:?Set REDIS_PASSWORD in .env}
      JWT_SECRET: ${JWT_SECRET:?Set JWT_SECRET in .env}
      JWT_REFRESH_SECRET: ${JWT_REFRESH_SECRET:?Set JWT_REFRESH_SECRET in .env}
      LIVEKIT_URL: wss://lk.${HOST:?Set HOST in .env}
      LIVEKIT_INTERNAL_URL: http://livekit:7880
      LIVEKIT_API_KEY: ${LIVEKIT_API_KEY:?Set LIVEKIT_API_KEY in .env}
      LIVEKIT_API_SECRET: ${LIVEKIT_API_SECRET:?Set LIVEKIT_API_SECRET in .env}
      # Caddy is the one proxy hop. The backend publishes no port, so it is only reachable through Caddy.
      TRUST_PROXY: 1
      REPLAY_SEGMENTS_PATH: /app/storage/replay-segments
      REPLAY_CLIPS_PATH: /app/backend/uploads/replays
    volumes:
      - uploads:/app/backend/uploads
      - replay-data:/app/storage/replay-segments  # shared with the replay recorder
    depends_on:
      volume-init:
        condition: service_completed_successfully
      postgres:
        condition: service_healthy
      redis:
        condition: service_healthy
      livekit:
        condition: service_started

  frontend:
    image: ghcr.io/semaphore-chat/semaphore-chat-frontend:latest
    restart: unless-stopped
    environment:
      BACKEND_URL: http://backend:3000
    depends_on:
      - backend

  livekit:
    image: livekit/livekit-server:v1.14.1
    restart: unless-stopped
    environment:
      LIVEKIT_CONFIG: |
        port: 7880
        rtc:
          tcp_port: 7881
          udp_port: 7882
          use_external_ip: true
        redis:
          address: redis:6379
          password: ${REDIS_PASSWORD}
        # Replay: keep H.264 for everyone (the recorder too) when a viewer needs the VP8 backup codec.
        video:
          codec_regression_threshold: 1
        keys:
          ${LIVEKIT_API_KEY}: ${LIVEKIT_API_SECRET}
        webhook:
          api_key: ${LIVEKIT_API_KEY}
          urls:
            - http://backend:3000/api/livekit/webhook
    ports:
      - "7881:7881"
      - "7882:7882/udp"

  volume-init:
    image: busybox
    volumes:
      - uploads:/uploads
      - replay-data:/out
    command: sh -c 'chown -R 1001:0 /uploads /out'
    restart: "no"

  recorder:
    image: ghcr.io/semaphore-chat/semaphore-chat-recorder:latest
    restart: unless-stopped
    environment:
      LIVEKIT_URL: ws://livekit:7880
      LIVEKIT_API_KEY: ${LIVEKIT_API_KEY}
      LIVEKIT_API_SECRET: ${LIVEKIT_API_SECRET}
      REDIS_HOST: redis
      REDIS_PASSWORD: ${REDIS_PASSWORD}
      RECORDER_OUTPUT_PATH: /out
    volumes:
      - replay-data:/out
    depends_on:
      volume-init:
        condition: service_completed_successfully
      livekit:
        condition: service_started
      redis:
        condition: service_healthy


  postgres:
    image: postgres:16-alpine
    restart: unless-stopped
    environment:
      POSTGRES_USER: semaphore
      POSTGRES_PASSWORD: ${POSTGRES_PASSWORD:?Set POSTGRES_PASSWORD in .env}
      POSTGRES_DB: semaphore
    healthcheck:
      test: ["CMD-SHELL", "pg_isready -U semaphore"]
      interval: 5s
      timeout: 5s
      retries: 10
    volumes:
      - pgdata:/var/lib/postgresql/data

  redis:
    image: redis:7.4-alpine
    restart: unless-stopped
    command: ["redis-server", "--requirepass", "${REDIS_PASSWORD:?Set REDIS_PASSWORD in .env}"]
    environment:
      REDISCLI_AUTH: ${REDIS_PASSWORD}  # for the healthcheck's redis-cli
    healthcheck:
      test: ["CMD", "redis-cli", "ping"]
      interval: 5s
      timeout: 10s
      retries: 10
    volumes:
      - redisdata:/data

volumes:
  pgdata:
  redisdata:
  uploads:
  replay-data:
  caddy_data:
  caddy_config:
```

#### Caddyfile

Save this as `Caddyfile` next to your `docker-compose.yml`:

```
{$HOST:?Set HOST in .env} {
	handle /api/* {
		reverse_proxy backend:3000
	}
	handle /socket.io/* {
		reverse_proxy backend:3000
	}
	handle {
		reverse_proxy frontend:5173
	}
}

lk.{$HOST} {
	reverse_proxy livekit:7880
}
```

#### Dynamic public IP (optional)

If your public IP changes (a residential connection), LiveKit has to restart when it does: see [Dynamic IP support](https://docs.semaphorechat.app/installation/docker-compose/#dynamic-ip-support) for a host cron job or an opt-in watcher container.

#### Port forwarding

| Port | Protocol | Service |
|------|----------|---------|
| 443 | TCP | HTTPS (frontend, backend, LiveKit signaling) |
| 80 | TCP | HTTP → HTTPS redirect |
| 7881 | TCP | LiveKit WebRTC (TCP) |
| 7882 | UDP | LiveKit WebRTC (UDP) |

</details>

<details>
<summary><strong>BYO reverse proxy</strong> — use your own (nginx, NPM, Traefik, etc.)</summary>

#### docker-compose.yml

```yaml
services:
  backend:
    image: ghcr.io/semaphore-chat/semaphore-chat-backend:latest
    restart: unless-stopped
    ports:
      # Localhost only: clients must reach the backend through your reverse proxy,
      # or they can spoof their IP with an X-Forwarded-For header.
      - "127.0.0.1:3000:3000"
    environment:
      DATABASE_URL: postgresql://semaphore:${POSTGRES_PASSWORD:?Set POSTGRES_PASSWORD in .env}@postgres:5432/semaphore
      REDIS_HOST: redis
      REDIS_PASSWORD: ${REDIS_PASSWORD:?Set REDIS_PASSWORD in .env}
      JWT_SECRET: ${JWT_SECRET:?Set JWT_SECRET in .env}
      JWT_REFRESH_SECRET: ${JWT_REFRESH_SECRET:?Set JWT_REFRESH_SECRET in .env}
      LIVEKIT_URL: wss://lk.${HOST:?Set HOST in .env}
      LIVEKIT_INTERNAL_URL: http://livekit:7880
      LIVEKIT_API_KEY: ${LIVEKIT_API_KEY:?Set LIVEKIT_API_KEY in .env}
      LIVEKIT_API_SECRET: ${LIVEKIT_API_SECRET:?Set LIVEKIT_API_SECRET in .env}
      # Must equal the number of proxy hops in front of the backend. See "Reverse proxy routing".
      TRUST_PROXY: 1
      REPLAY_SEGMENTS_PATH: /app/storage/replay-segments
      REPLAY_CLIPS_PATH: /app/backend/uploads/replays
    volumes:
      - uploads:/app/backend/uploads
      - replay-data:/app/storage/replay-segments  # shared with the replay recorder
    depends_on:
      volume-init:
        condition: service_completed_successfully
      postgres:
        condition: service_healthy
      redis:
        condition: service_healthy
      livekit:
        condition: service_started

  frontend:
    image: ghcr.io/semaphore-chat/semaphore-chat-frontend:latest
    restart: unless-stopped
    ports:
      # Localhost only: your reverse proxy on this host forwards to it, and
      # it must be the only way in (its X-Forwarded-For is trusted below)
      - "127.0.0.1:5173:5173"
    environment:
      BACKEND_URL: http://backend:3000
      # Believe the proxy's X-Forwarded-For (it connects from a private or
      # loopback address). Unset = trust nobody. See "Reverse proxy routing".
      TRUSTED_PROXIES: 127.0.0.0/8 10.0.0.0/8 172.16.0.0/12 192.168.0.0/16 100.64.0.0/10 ::1/128 fc00::/7
    depends_on:
      - backend

  livekit:
    image: livekit/livekit-server:v1.14.1
    restart: unless-stopped
    environment:
      LIVEKIT_CONFIG: |
        port: 7880
        rtc:
          tcp_port: 7881
          udp_port: 7882
          use_external_ip: true
        redis:
          address: redis:6379
          password: ${REDIS_PASSWORD}
        # Replay: keep H.264 for everyone (the recorder too) when a viewer needs the VP8 backup codec.
        video:
          codec_regression_threshold: 1
        keys:
          ${LIVEKIT_API_KEY}: ${LIVEKIT_API_SECRET}
        webhook:
          api_key: ${LIVEKIT_API_KEY}
          urls:
            - http://backend:3000/api/livekit/webhook
    ports:
      - "7880:7880"
      - "7881:7881"
      - "7882:7882/udp"

  volume-init:
    image: busybox
    volumes:
      - uploads:/uploads
      - replay-data:/out
    command: sh -c 'chown -R 1001:0 /uploads /out'
    restart: "no"

  recorder:
    image: ghcr.io/semaphore-chat/semaphore-chat-recorder:latest
    restart: unless-stopped
    environment:
      LIVEKIT_URL: ws://livekit:7880
      LIVEKIT_API_KEY: ${LIVEKIT_API_KEY}
      LIVEKIT_API_SECRET: ${LIVEKIT_API_SECRET}
      REDIS_HOST: redis
      REDIS_PASSWORD: ${REDIS_PASSWORD}
      RECORDER_OUTPUT_PATH: /out
    volumes:
      - replay-data:/out
    depends_on:
      volume-init:
        condition: service_completed_successfully
      livekit:
        condition: service_started
      redis:
        condition: service_healthy


  postgres:
    image: postgres:16-alpine
    restart: unless-stopped
    environment:
      POSTGRES_USER: semaphore
      POSTGRES_PASSWORD: ${POSTGRES_PASSWORD:?Set POSTGRES_PASSWORD in .env}
      POSTGRES_DB: semaphore
    healthcheck:
      test: ["CMD-SHELL", "pg_isready -U semaphore"]
      interval: 5s
      timeout: 5s
      retries: 10
    volumes:
      - pgdata:/var/lib/postgresql/data

  redis:
    image: redis:7.4-alpine
    restart: unless-stopped
    command: ["redis-server", "--requirepass", "${REDIS_PASSWORD:?Set REDIS_PASSWORD in .env}"]
    environment:
      REDISCLI_AUTH: ${REDIS_PASSWORD}  # for the healthcheck's redis-cli
    healthcheck:
      test: ["CMD", "redis-cli", "ping"]
      interval: 5s
      timeout: 10s
      retries: 10
    volumes:
      - redisdata:/data

volumes:
  pgdata:
  redisdata:
  uploads:
  replay-data:
```

#### Reverse proxy routing

The frontend's built-in nginx already proxies `/api` and `/socket.io` to the backend internally. Your reverse proxy only needs to route by domain — no path splitting required:

| Domain | Destination | Notes |
|--------|-------------|-------|
| `your-domain.com` | `localhost:5173` | Frontend (handles `/api` and `/socket.io` internally) |
| `lk.your-domain.com` | `localhost:7880` | LiveKit signaling — ensure WebSocket upgrade headers are forwarded |

Routed this way, the frontend's nginx is the backend's one trusted proxy hop (`TRUST_PROXY: 1`). nginx takes the client address from your proxy's `X-Forwarded-For` when the proxy's address is in `TRUSTED_PROXIES` (the example lists the private and loopback ranges) and passes it on, so rate limits and session IPs are per client. `TRUSTED_PROXIES` is opt-in: unset, nginx trusts nobody, and behind a proxy all clients then share one rate-limit bucket. Set it only while port 5173 is reachable through your proxy alone; a client that reaches it directly from a trusted address can spoof its IP. Have your proxy set `X-Forwarded-For`. Keep `TRUST_PROXY` equal to the real number of hops, and never publish port 3000 beyond localhost: a client that reaches the backend directly can spoof its IP.

#### Dynamic public IP (optional)

If your public IP changes (a residential connection), LiveKit has to restart when it does: see [Dynamic IP support](https://docs.semaphorechat.app/installation/docker-compose/#dynamic-ip-support) for a host cron job or an opt-in watcher container.

#### Port forwarding

| Port | Protocol | Service |
|------|----------|---------|
| 443 | TCP | Your reverse proxy |
| 7881 | TCP | LiveKit WebRTC (TCP) |
| 7882 | UDP | LiveKit WebRTC (UDP) |

</details>

### 2. Configure environment

Create a `.env` file next to your `docker-compose.yml`. Your domain needs two DNS records pointing to your server — `HOST` and `lk.HOST` (e.g. `semaphore.example.com` and `lk.semaphore.example.com`), or a wildcard `*.semaphore.example.com`.

```bash
cat > .env <<EOF
HOST=semaphore.example.com
JWT_SECRET=$(openssl rand -base64 64 | tr -d '\n')
JWT_REFRESH_SECRET=$(openssl rand -base64 64 | tr -d '\n')
POSTGRES_PASSWORD=$(openssl rand -hex 24)
REDIS_PASSWORD=$(openssl rand -hex 24)
LIVEKIT_API_KEY=API$(openssl rand -hex 6)
LIVEKIT_API_SECRET=$(openssl rand -hex 32)
EOF
```

Every secret gets its own random value: the backend refuses to start with an empty, placeholder or reused secret, or one shorter than 32 characters. Replace `semaphore.example.com` with your domain.

### 3. Start

```bash
docker compose up -d
```

### 4. Open Semaphore Chat

Visit `https://<your-domain>` and run the setup wizard. It asks for the setup token the backend prints in its log: `docker compose logs backend | grep "Setup token:"` (see [First Run](https://docs.semaphorechat.app/installation/first-run/)).

For more details, see the [full installation guide](https://docs.semaphorechat.app/installation/docker-compose/).

## Development

For contributors working on Semaphore Chat itself — clone the repo and use the dev Compose file which mounts source code with hot reload:

```bash
git clone https://github.com/semaphore-chat/semaphore-chat.git
cd semaphore-chat
docker compose up
```

All development happens inside Docker containers — never run pnpm/npm/node directly on the host.

```bash
# Run backend tests
docker compose run --rm backend pnpm run test

# Run frontend tests
docker compose run --rm frontend pnpm run test

# Lint
docker compose run --rm backend pnpm run lint

# Push database schema
docker compose run --rm backend pnpm run prisma
```

These commands drive the dev stack in your clone. Working in a git worktree, or on several branches at once? Use `scripts/test-stack.sh <ticket> run-backend|run-frontend <cmd>` instead: it runs everything on one shared Docker network rather than creating a compose project (and a network) per checkout. See [Test Stacks](https://docs.semaphorechat.app/contributing/testing/#test-stacks-and-the-shared-docker-network).

See [CONTRIBUTING.md](./CONTRIBUTING.md) and the [developer docs](https://docs.semaphorechat.app) for more.

## Deployment

- **Docker Compose** — The [installation guide](https://docs.semaphorechat.app/installation/docker-compose/) covers everything from first launch to production with reverse proxy, TLS, and backups.

- **Kubernetes** — Deploy with the official Helm chart:
  ```bash
  helm install semaphore-chat oci://ghcr.io/semaphore-chat/semaphore-chat/charts/semaphore-chat
  ```
  See the [Helm chart README](./helm/semaphore-chat/README.md) and [Kubernetes guide](https://docs.semaphorechat.app/installation/kubernetes/).

- **Desktop and Android apps** — Downloads for Windows, Linux and Android are on the [latest release](https://github.com/semaphore-chat/semaphore-chat/releases/latest).

- **Docker images** — `ghcr.io/semaphore-chat/semaphore-chat-backend` and `ghcr.io/semaphore-chat/semaphore-chat-frontend`

## Documentation

- Full docs: [docs.semaphorechat.app](https://docs.semaphorechat.app)
- API docs: Swagger UI at `/api` when running locally

## Contributing

See [CONTRIBUTING.md](./CONTRIBUTING.md) for guidelines on bug reports, feature requests, and code contributions.

## Security

To report a vulnerability, see [SECURITY.md](./SECURITY.md).

## License

Semaphore Chat is **dual-licensed**:

- **AGPLv3** (default) — free for everyone, including commercial use, as long as you comply with AGPL terms (see [LICENSE](./LICENSE.md)).
- **Commercial License** — available for those who want to keep modifications proprietary or avoid AGPL source-sharing obligations (see [LICENSE_COM](./LICENSE_COM.md) and [LICENSE-FAQ.md](./LICENSE-FAQ.md)).

Contact us for commercial licensing — licensing {at} semaphorechat [dot] app
