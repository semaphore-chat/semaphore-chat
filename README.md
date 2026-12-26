[![License: AGPL-3.0-only](https://img.shields.io/badge/license-AGPL--3.0--only-blue)](LICENSE.md)
[![Backend Coverage](https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/badges/backend-coverage.svg)](https://github.com/semaphore-chat/semaphore-chat/actions/workflows/backend-tests.yml)
[![Frontend Coverage](https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/badges/frontend-coverage.svg)](https://github.com/semaphore-chat/semaphore-chat/actions/workflows/frontend-tests.yml)
[![Docs](https://img.shields.io/badge/docs-docs.semaphorechat.app-blue)](https://docs.semaphorechat.app)

# Semaphore Chat

Semaphore Chat is a self-hosted, free, open-source chat app for communities and friends: text, voice and video, screen sharing with audio, and replay clips. You run the server. People use the native apps for Windows, Linux and Android, or the web app, which also runs on iPhone and iPad from the Home Screen.

**Get the apps** (they connect to your server):
[Windows](https://github.com/semaphore-chat/semaphore-chat/releases/latest/download/Semaphore-Chat-Windows.exe) ·
[Linux AppImage](https://github.com/semaphore-chat/semaphore-chat/releases/latest/download/Semaphore-Chat-Linux.AppImage) ·
[.deb](https://github.com/semaphore-chat/semaphore-chat/releases/latest/download/Semaphore-Chat-Linux.deb) ·
[.rpm](https://github.com/semaphore-chat/semaphore-chat/releases/latest/download/Semaphore-Chat-Linux.rpm) ·
[Android](https://github.com/semaphore-chat/semaphore-chat/releases/latest/download/Semaphore-Chat-Android.apk) ·
[install notes](https://docs.semaphorechat.app/installation/desktop-app/)

**Run a server:** see the [Quickstart](#quickstart).

Messages, files and calls are encrypted in transit when you serve over HTTPS. They are **not** end-to-end encrypted: whoever runs the server can read them.

Found a bug? Please [open an issue](https://github.com/semaphore-chat/semaphore-chat/issues).

<p align="center">
  <a href="https://docs.semaphorechat.app/tour/"><img src="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/native/hero.webp" width="960" alt="The desktop app on a community channel, with the Android app beside it."></a>
  <br>
  <sub><a href="https://docs.semaphorechat.app/tour/">Take the full tour →</a></sub>
</p>

<table>
  <tr>
    <td width="33%" align="center" valign="top">
      <a href="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/native/cameras.webp"><img src="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/native/cameras.webp" alt="Four cameras on (pets, dinner, views), one person with the camera off, two speaking."></a>
      <br><sub>Voice and video rooms</sub>
    </td>
    <td width="33%" align="center" valign="top">
      <a href="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/native/screen.webp"><img src="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/native/screen.webp" alt="A friend's game, spotlight layout, with who else is live in the sidebar."></a>
      <br><sub>Screen sharing with audio</sub>
    </td>
    <td width="33%" align="center" valign="top">
      <a href="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/native/thread.webp"><img src="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/native/thread.webp" alt="A side conversation open beside the channel."></a>
      <br><sub>Threads for side conversations</sub>
    </td>
  </tr>
  <tr>
    <td width="33%" align="center" valign="top">
      <a href="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/native/clips.webp"><img src="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/native/clips.webp" alt="Four saved replay clips, public or private."></a>
      <br><sub>Clip the last few minutes</sub>
    </td>
    <td width="33%" align="center" valign="top">
      <a href="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/native/themes.webp"><img src="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/native/themes.webp" alt="Appearance settings with the built-in themes and background colors."></a>
      <br><sub>Themes, dark and light</sub>
    </td>
    <td width="33%" align="center" valign="top">
      <a href="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/native/light-chat.webp"><img src="https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/media/native/light-chat.webp" alt="The same channel in Red, light mode."></a>
      <br><sub>Any color, light or dark</sub>
    </td>
  </tr>
</table>

<details>
<summary>Picture credits</summary>

Some pictures show other people's art inside the app:

- [Big Buck Bunny, Landscape](https://commons.wikimedia.org/wiki/File:Big.Buck.Bunny.-.Landscape.png), (c) 2008 Blender Foundation / www.bigbuckbunny.org, [CC BY 3.0](https://creativecommons.org/licenses/by/3.0), resized
- [STK track 5](https://commons.wikimedia.org/wiki/File:STK_track_5.png), SuperTuxKart contributors, [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/), resized
- [0 A.D. - Iberian curtain walls](https://commons.wikimedia.org/wiki/File:0_A.D._-_Iberian_curtain_walls.png), Wildfire Games, [CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0), cropped
- [Xonotic 0.8.2 rocket](https://commons.wikimedia.org/wiki/File:Xonotic_0.8.2_rocket.jpg), Xonotic developers, [GPL](https://www.gnu.org/licenses/gpl.html), cropped
- [Veloren 0.17 sunset](https://commons.wikimedia.org/wiki/File:Veloren-0.17-screenshot-sunset.jpg), screenshot by Antimundo, game art by the Veloren contributors, [GPL-3.0](https://www.gnu.org/licenses/gpl-3.0.html)

Photos and avatars are CC0 pictures from Wikimedia Commons. Community logos and plain color banners were drawn for this project.

</details>

## Features

- **Native apps**: Windows, Linux and Android, with notifications, automatic updates and, on the desktop, a system tray
- **Messaging**: text channels with mentions, reactions, threads, read receipts and file attachments up to about 2 GB (1 GB by default)
- **Voice and video**: calls through LiveKit, with screen sharing and system audio from the desktop app
- **Screen share and voice without a paid tier**: share at the resolution and frame rate you pick, up to 4K at 60 fps (about 9 Mbps at 1080p60, 25 Mbps at 4K60), with lower layers for weaker connections; Opus voice at 96 kbps by default, up to 128 kbps. See [Voice & Screen Share Quality](https://docs.semaphorechat.app/architecture/voice-video-quality/)
- **Replay clips**: the server keeps a rolling recording of a screen share when the person sharing turns it on, so you can clip the last 1 to 10 minutes, trim it, and post it or keep it in your library
- **Communities**: text and voice channels, private channels, direct messages and group DMs
- **Themes**: 33 named themes and your own colors, on web, desktop and Android
- **Sign-in**: accounts on your server, or your own OpenID Connect provider
- **Administration**: roles with granular permissions, bans and timeouts, moderation logs, per-user storage quotas
- **Phones**: the Android app, or the web app on iPhone and iPad added to the Home Screen, with push notifications
- **Self-hosted**: Docker Compose or Kubernetes, with upload limits you choose

## Architecture

```mermaid
graph LR
    Client[Apps and browsers] --> Proxy[Reverse Proxy<br/>nginx / Caddy]
    Proxy -->|/| Frontend[Frontend<br/>React + Nginx<br/>:5173]
    Proxy -->|/api, /socket.io| Backend[Backend<br/>NestJS<br/>:3000]
    Backend --> PostgreSQL[(PostgreSQL<br/>:5432)]
    Backend --> Redis[(Redis<br/>:6379)]
    Backend --> LiveKit[LiveKit Server]
    Client -->|media| LiveKit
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

You need Docker with Compose v2, a domain name, and a machine your users can reach.

**Upgrading an existing install?** Don't paste these files over yours. A PostgreSQL volume only starts with the major version that created it (older examples here used 16), so keep your `postgres` image tag. Follow [Updating](https://docs.semaphorechat.app/installation/docker-compose/#updating).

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
      # The contact push services see. Apple's (iPhone) refuses a server without a real one.
      VAPID_SUBJECT: ${VAPID_SUBJECT:-https://${HOST}}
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
    image: postgres:17-alpine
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
{$HOST} {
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

These are the only ports that need to be reachable from outside. Open them in the machine's firewall, and forward them on your router if the server is behind one.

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
      # The contact push services see. Apple's (iPhone) refuses a server without a real one.
      VAPID_SUBJECT: ${VAPID_SUBJECT:-https://${HOST}}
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
    image: postgres:17-alpine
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

If your reverse proxy itself runs in a container (Nginx Proxy Manager, for example), it can't reach `127.0.0.1`: put it on this Compose project's network and forward to `frontend:5173` and `livekit:7880` instead.

#### Dynamic public IP (optional)

If your public IP changes (a residential connection), LiveKit has to restart when it does: see [Dynamic IP support](https://docs.semaphorechat.app/installation/docker-compose/#dynamic-ip-support) for a host cron job or an opt-in watcher container.

#### Port forwarding

Only these need to be reachable from outside. Ports 3000, 5173 and 7880 don't: your proxy reaches them on the machine itself (7880 is published on all interfaces, so block it in the firewall if you like).

| Port | Protocol | Service |
|------|----------|---------|
| 443 | TCP | Your reverse proxy |
| 80 | TCP | Your reverse proxy, if it redirects or gets certificates over HTTP |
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
cp backend/env.sample backend/.env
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

# Generate the Prisma client and run migrations
docker compose run --rm backend pnpm run prisma
```

These commands drive the dev stack in your clone. Working in a git worktree, or on several branches at once? Use `scripts/test-stack.sh <ticket> run-backend|run-frontend <cmd>` instead: it runs everything on one shared Docker network rather than creating a compose project (and a network) per checkout. See [Test Stacks](https://docs.semaphorechat.app/contributing/testing/#test-stacks-and-the-shared-docker-network).

See [CONTRIBUTING.md](./CONTRIBUTING.md) and the [developer docs](https://docs.semaphorechat.app) for more.

## Deployment

- **Docker Compose** — The [installation guide](https://docs.semaphorechat.app/installation/docker-compose/) covers everything from first launch to production with reverse proxy, TLS, and backups.

- **Kubernetes** — Deploy with the official Helm chart:
  The chart is at `oci://ghcr.io/semaphore-chat/semaphore-chat/charts/semaphore-chat` and needs secrets and a values file before it installs.
  See the [Helm chart README](./helm/semaphore-chat/README.md) and [Kubernetes guide](https://docs.semaphorechat.app/installation/kubernetes/).

- **Desktop and Android apps** — Downloads for Windows, Linux and Android are on the [latest release](https://github.com/semaphore-chat/semaphore-chat/releases/latest).

- **Docker images** — `ghcr.io/semaphore-chat/semaphore-chat-backend` and `ghcr.io/semaphore-chat/semaphore-chat-frontend`

## Documentation

- Full docs: [docs.semaphorechat.app](https://docs.semaphorechat.app)
- API docs: Swagger UI at `http://localhost:3000/api-docs` on the development stack (off in production)

## Contributing

See [CONTRIBUTING.md](./CONTRIBUTING.md) for guidelines on bug reports, feature requests, and code contributions.

## Security

To report a vulnerability, see [SECURITY.md](./SECURITY.md).

## License

Semaphore Chat is licensed under the [GNU Affero General Public License, version 3 only](./LICENSE.md) (AGPL-3.0-only). It is free to use, including commercially, and you may charge for hosting it, as long as you follow the AGPL.
