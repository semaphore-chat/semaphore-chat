# Docker Compose

Deploy Semaphore Chat with Docker Compose — from first launch to production.

## Prerequisites

- **[Docker](https://docs.docker.com/get-docker/)** (v20+) and **Docker Compose** (v2+)
- A domain name pointing to your server (e.g. `semaphore.example.com`), and a second name for LiveKit (`lk.semaphore.example.com`) if you use the bundled LiveKit
- `openssl`, to generate the secrets
- A machine your users can reach: see the ports listed under [Start all services](#3-start-all-services)

## Choose your setup

Three options depending on your existing infrastructure:

=== "With Caddy"

    Includes Caddy as a reverse proxy with automatic HTTPS via Let's Encrypt, plus a bundled LiveKit server. Everything you need in one Compose file.

=== "Batteries included"

    Bundles a LiveKit server for voice and video, but no reverse proxy — use this if you already run one (nginx, NPM, Traefik, etc.).

=== "Bring your own LiveKit"

    No reverse proxy, no LiveKit — use this if you already run both. Voice/video are disabled until you add your LiveKit credentials.

!!! tip "Mixing and matching"
    These are starting points. The core services (backend, frontend, postgres, redis) are the same across all three. The differences are whether Caddy and/or LiveKit are included. You can add Caddy from the first tab to either of the other setups, or remove LiveKit from the first tab if you bring your own.

## Install

### 1. Create the Compose file

```bash
mkdir semaphore-chat && cd semaphore-chat
```

Copy the Compose file for your chosen setup:

=== "With Caddy"

    ```yaml title="docker-compose.yml"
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
          REPLAY_SEGMENTS_PATH: /app/storage/replay-segments
          # Saved clips, inside the uploads volume so they survive updates
          REPLAY_CLIPS_PATH: /app/backend/uploads/replays
          # Caddy is the one proxy hop. The backend publishes no port, so it is only reachable through Caddy.
          TRUST_PROXY: 1
          # Variables in .env reach the backend only when listed here. For
          # signing in with your own provider you may need:
          # PUBLIC_APP_URL: https://${HOST}
          # NODE_EXTRA_CA_CERTS: /certs/ca.pem  # also mount the file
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
            # Required for replay: keep H.264 for everyone when a viewer needs the VP8 backup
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

    **You also need a `Caddyfile`** next to your `docker-compose.yml`:

    ```title="Caddyfile"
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

    **What's in this setup:**

    - **Caddy** handles TLS automatically via Let's Encrypt — routes `/api/*` and `/socket.io/*` to the backend, everything else to the frontend, and `lk.` subdomain to LiveKit signaling
    - **LiveKit** uses `udp_port` to multiplex all WebRTC UDP traffic through a single port (no user cap, no port range to forward)
    - **`use_external_ip: true`** — LiveKit discovers its public IP via STUN
    - **A changing public IP** needs a LiveKit restart: see [Dynamic IP support](#dynamic-ip-support)
    - **`LIVEKIT_INTERNAL_URL`** — the backend uses this Docker-internal address for server-to-server API calls, while `LIVEKIT_URL` is the browser-facing address returned to clients
    - The LiveKit API key/secret are shared between the backend and LiveKit — the backend uses them to generate tokens and LiveKit uses them to sign webhook payloads
    - **TURN is not enabled** — the LiveKit config in this file has no `turn:` section, so there is no 443 fallback out of the box. Add one for users on networks that only allow HTTPS: [TURN behind a reverse proxy](livekit-turn.md)

=== "Batteries included"

    ```yaml title="docker-compose.yml"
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
          # Must equal the number of proxy hops in front of the backend. See "Reverse proxy and HTTPS".
          TRUST_PROXY: 1
          REPLAY_SEGMENTS_PATH: /app/storage/replay-segments
          # Saved clips, inside the uploads volume so they survive updates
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
          # it must be the only way in (its X-Forwarded-For is trusted below).
          - "127.0.0.1:5173:5173"
        environment:
          BACKEND_URL: http://backend:3000
          # Believe the proxy's X-Forwarded-For (it connects from a private or
          # loopback address). Unset = trust nobody.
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
            # Required for replay: keep H.264 for everyone when a viewer needs the VP8 backup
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

    **What's in the LiveKit config:**

    - `udp_port: 7882` — multiplexes all WebRTC UDP traffic through a single port (no user cap, no port range to forward)
    - `use_external_ip: true` — LiveKit discovers its public IP via STUN
    - `keys` — the API key/secret pair must match what the backend uses, and the **secret must be at least 32 characters** or LiveKit will refuse to start
    - `webhook` — pre-configured to send voice presence events back to the backend (requires `api_key` to sign payloads)
    - `LIVEKIT_INTERNAL_URL` — the backend uses this Docker-internal address for server-to-server API calls, while `LIVEKIT_URL` is the browser-facing address returned to clients
    - **A changing public IP** needs a LiveKit restart: see [Dynamic IP support](#dynamic-ip-support)
    - **TURN is not enabled** — the LiveKit config in this file has no `turn:` section, so there is no 443 fallback out of the box. Add one for users on networks that only allow HTTPS: [TURN behind a reverse proxy](livekit-turn.md)

    **You need to configure your reverse proxy** to route traffic to these services. See [Reverse proxy and HTTPS](#reverse-proxy-and-https) below.

=== "Bring your own LiveKit"

    ```yaml title="docker-compose.yml"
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
          # Must equal the number of proxy hops in front of the backend. See "Reverse proxy and HTTPS".
          TRUST_PROXY: 1
          # Uncomment and fill in to enable voice/video:
          # LIVEKIT_URL: ${LIVEKIT_URL:-}
          # LIVEKIT_API_KEY: ${LIVEKIT_API_KEY:-}
          # LIVEKIT_API_SECRET: ${LIVEKIT_API_SECRET:-}
        volumes:
          - uploads:/app/backend/uploads
        depends_on:
          volume-init:
            condition: service_completed_successfully
          postgres:
            condition: service_healthy
          redis:
            condition: service_healthy

      volume-init:
        image: busybox
        volumes:
          - uploads:/uploads
        command: chown -R 1001:0 /uploads
        restart: "no"

      frontend:
        image: ghcr.io/semaphore-chat/semaphore-chat-frontend:latest
        restart: unless-stopped
        ports:
          # Localhost only: your reverse proxy on this host forwards to it, and
          # it must be the only way in (its X-Forwarded-For is trusted below).
          - "127.0.0.1:5173:5173"
        environment:
          BACKEND_URL: http://backend:3000
          # Believe the proxy's X-Forwarded-For (it connects from a private or
          # loopback address). Unset = trust nobody.
          TRUSTED_PROXIES: 127.0.0.0/8 10.0.0.0/8 172.16.0.0/12 192.168.0.0/16 100.64.0.0/10 ::1/128 fc00::/7
        depends_on:
          - backend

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
    ```

    To enable voice/video later, uncomment the `LIVEKIT_*` lines and add your credentials to `.env`. See [Connecting your LiveKit server](#connecting-your-livekit-server) below.

### 2. Configure environment

Create a `.env` file next to your `docker-compose.yml`:

=== "With Caddy"

    Your domain needs two DNS records pointing to your server — `HOST` and `lk.HOST` (e.g. `semaphore.example.com` and `lk.semaphore.example.com`), or a wildcard `*.semaphore.example.com`.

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

=== "Batteries included"

    Your domain needs two DNS records pointing to your server — `HOST` and `lk.HOST` (e.g. `semaphore.example.com` and `lk.semaphore.example.com`), or a wildcard `*.semaphore.example.com`.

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

=== "Bring your own LiveKit"

    ```bash
    cat > .env <<EOF
    JWT_SECRET=$(openssl rand -base64 64 | tr -d '\n')
    JWT_REFRESH_SECRET=$(openssl rand -base64 64 | tr -d '\n')
    POSTGRES_PASSWORD=$(openssl rand -hex 24)
    REDIS_PASSWORD=$(openssl rand -hex 24)
    
    # Uncomment and fill in to enable voice/video (all three or none):
    # LIVEKIT_URL=wss://your-livekit-server.com
    # LIVEKIT_API_KEY=
    # LIVEKIT_API_SECRET=
    EOF
    ```

Replace `semaphore.example.com` with your domain.

!!! warning "Security"
    Every secret needs its own random value. The backend refuses to start with an empty, placeholder (`replace-with-...`, `CHANGE-ME-...`, `your-...`) or reused secret, a secret shorter than 32 characters, or LiveKit's `devkey` sample pair, and its log names the variable to fix. To make one by hand: `openssl rand -base64 64 | tr -d '\n'`.

!!! note "Database and Redis passwords on an existing install"
    `POSTGRES_PASSWORD` only takes effect when the database volume is first created. If you set up Semaphore Chat with the older examples (`POSTGRES_PASSWORD: semaphore`), either keep `POSTGRES_PASSWORD=semaphore` in `.env`, or change it in the database first: `docker compose exec postgres psql -U semaphore -c "ALTER USER semaphore PASSWORD '<new password>'"`, then put the new value in `.env` and run `docker compose up -d`. Redis keeps no password on disk, so `REDIS_PASSWORD` takes effect on the next `docker compose up -d`.

See the [Configuration](configuration.md) page for the full environment variable reference.

### 3. Start all services

```bash
docker compose up -d
```

=== "With Caddy"

    Caddy will automatically obtain TLS certificates from Let's Encrypt for your domain.

    | Service | Description | URL |
    |---------|------------|-----|
    | **Caddy** | Reverse proxy with automatic HTTPS | `https://your-domain.com` |
    | **Frontend** | React app (behind Caddy) | — |
    | **Backend** | NestJS API (behind Caddy) | — |
    | **LiveKit** | Voice/video media server | `wss://lk.your-domain.com` |
    | **PostgreSQL** | Database | internal only |
    | **Redis** | Cache and pub/sub | internal only |

    **Port forwarding** — forward these on your router:

    | Port | Protocol | Service |
    |------|----------|---------|
    | 443 | TCP | HTTPS (frontend, backend, LiveKit signaling) |
    | 80 | TCP | HTTP → HTTPS redirect |
    | 7881 | TCP | LiveKit WebRTC (TCP) |
    | 7882 | UDP | LiveKit WebRTC (UDP) |

    Nothing else needs to be reachable from outside. Open these in the machine's firewall too.

=== "Batteries included"

    | Service | Description | URL |
    |---------|------------|-----|
    | **Frontend** | Nginx serving the React app | `http://localhost:5173` |
    | **Backend** | NestJS API | `http://localhost:3000` |
    | **LiveKit** | Voice/video media server | `wss://lk.your-domain.com` |
    | **PostgreSQL** | Database | internal only |
    | **Redis** | Cache and pub/sub | internal only |

    **Port forwarding** — only these need to be reachable from outside:

    | Port | Protocol | Service |
    |------|----------|---------|
    | 443 | TCP | Your reverse proxy |
    | 80 | TCP | Your reverse proxy, if it redirects or gets certificates over HTTP |
    | 7881 | TCP | LiveKit WebRTC (TCP) |
    | 7882 | UDP | LiveKit WebRTC (UDP) |

    The frontend's built-in nginx already proxies `/api` and `/socket.io` to the backend internally. Your reverse proxy only needs to route by domain:

    | Domain | Destination | Notes |
    |--------|-------------|-------|
    | `your-domain.com` | `localhost:5173` | Frontend (handles `/api` and `/socket.io` internally) |
    | `lk.your-domain.com` | `localhost:7880` | LiveKit signaling — ensure WebSocket upgrade headers are forwarded |

    Ports 3000 and 5173 listen on `127.0.0.1` only. Port 7880 is published on all interfaces; your proxy needs it, but the internet doesn't. If your reverse proxy runs in a container (Nginx Proxy Manager, for example), it can't reach `127.0.0.1`: put it on this Compose project's network and forward to `frontend:5173` and `livekit:7880`.

=== "Bring your own LiveKit"

    | Service | Description | URL |
    |---------|------------|-----|
    | **Frontend** | Nginx serving the React app | `http://localhost:5173` |
    | **Backend** | NestJS API | `http://localhost:3000` |
    | **PostgreSQL** | Database | internal only |
    | **Redis** | Cache and pub/sub | internal only |

    Only your reverse proxy (443, and 80 if it uses it) needs to be reachable from outside, plus whatever your own LiveKit server needs.

### 4. Open Semaphore Chat

Visit your domain (or `http://localhost:5173` without Caddy) in your browser. You're ready to [run the setup wizard](first-run.md); it asks for the setup token from `docker compose logs backend | grep "Setup token:"`.

## Stopping and restarting

```bash
# Stop all services
docker compose down

# Start again (data is persisted in Docker volumes)
docker compose up -d

# Full reset: DELETES all accounts, messages and files
docker compose down -v
```

## Connecting your LiveKit server

If you chose the "Bring your own LiveKit" setup, follow these steps to enable voice and video.

!!! warning "LiveKit server 1.7 or later required"
    Semaphore Chat needs LiveKit server **1.7+** (LiveKit Cloud is always current; the bundled `livekit/livekit-server:v1.14.1` image qualifies). It relies on participant attributes, which older servers don't support, to end a user's voice access when they log out, their session is revoked, their password changes, or they are banned or deleted. With an older server, someone who just logged in again after a password change can be removed from voice as if they were using an old token.

!!! warning "Running your own LiveKit? Upgrade to 1.14.1"
    LiveKit [1.14.0](https://github.com/livekit/livekit/releases/tag/v1.14.0) is a security release and [1.14.1](https://github.com/livekit/livekit/releases/tag/v1.14.1) is its follow-up. Move your server to v1.14.1 or later. Older servers still work with Semaphore Chat, but lack those fixes.

!!! note "LiveKit images are pinned, not `:latest`"
    The Compose examples use `livekit/livekit-server:v1.14.1` instead of `:latest`, so a deployment gets the same release the docs and tests were run against. To bump: change the tag in `docker-compose.yml` (and `docker-compose.voice-e2e.yml`), then `docker compose pull livekit`. Any LiveKit server 1.7+ works, and LiveKit Cloud needs no pin. Check the current releases at [livekit/livekit](https://github.com/livekit/livekit/releases).

### LiveKit Cloud

1. **Sign up** at [LiveKit Cloud](https://cloud.livekit.io/) and create a project
2. **Add credentials** to your `.env`:
    ```env
    LIVEKIT_URL=wss://your-project.livekit.cloud
    LIVEKIT_API_KEY=your-api-key
    LIVEKIT_API_SECRET=your-api-secret
    ```
3. **Uncomment** the `LIVEKIT_*` lines in `docker-compose.yml`
4. **Configure webhooks** in the LiveKit Cloud dashboard — set the URL to `https://your-domain.com/api/livekit/webhook`
5. **Restart**: `docker compose down && docker compose up -d`

!!! note "Replay needs the replay recorder"
    Replay capture needs the replay recorder and a volume shared with the backend; see [Replay capture](#replay-capture-replay-recorder). LiveKit Cloud needs no other change: the recorder subscribes over the normal WebRTC API.

### Self-hosted LiveKit

1. **Add credentials** to your `.env`:
    ```env
    LIVEKIT_URL=wss://your-livekit-server.com
    LIVEKIT_API_KEY=your-api-key
    LIVEKIT_API_SECRET=your-api-secret
    ```
2. **Uncomment** the `LIVEKIT_*` lines in `docker-compose.yml`
3. **Configure webhooks** on your LiveKit server to send events to `https://your-domain.com/api/livekit/webhook`
4. **Restart**: `docker compose down && docker compose up -d`

!!! tip "When browser and backend URLs differ"
    If the backend can't reach LiveKit at the same URL the browser uses (e.g., different networks), set `LIVEKIT_INTERNAL_URL` to the backend-reachable address. The backend uses this for server-to-server API calls while `LIVEKIT_URL` is returned to browsers. See the [Configuration](configuration.md) page for details.

!!! tip "Users on restricted networks can't join voice"
    Direct WebRTC uses UDP 7882 (and TCP 7881). If some users are on networks that only allow 80/443, enable LiveKit's built-in TURN server so media falls back to TLS on 443; no extra media ports need opening. See [TURN behind a reverse proxy](livekit-turn.md) — especially if a reverse proxy already owns port 443.

## Going to production

### Architecture overview

```mermaid
graph LR
    Client[Browser] --> Proxy[Reverse Proxy<br/>nginx / Caddy]
    Proxy -->|/| Frontend[Frontend<br/>React + Nginx<br/>:5173]
    Proxy -->|/api, /socket.io| Backend[Backend<br/>NestJS<br/>:3000]
    Backend --> PostgreSQL[(PostgreSQL<br/>:5432)]
    Backend --> Redis[(Redis<br/>:6379)]
    Backend --> LiveKit[LiveKit Server]
```

!!! danger "Change all default secrets"
    Generate unique random values for **every** secret. Never commit `.env` files to version control.

### Reverse proxy and HTTPS

If you chose the "With Caddy" setup, this is already handled. For the other setups, place a reverse proxy in front of Semaphore Chat to handle TLS termination:

- Proxy `your-domain.com` to the frontend (port 5173) — the frontend's nginx handles `/api` and `/socket.io` routing to the backend internally
- Proxy `lk.your-domain.com` to LiveKit signaling (port 7880)
- Ensure WebSocket upgrade headers are forwarded for LiveKit
- Have the proxy send `X-Forwarded-Proto` (Caddy, Traefik and ingress-nginx do by default; plain nginx needs `proxy_set_header X-Forwarded-Proto $scheme;`). The backend marks its sign-in cookies `Secure` when it says `https` (`COOKIE_SECURE=auto`, see [Configuration](configuration.md#core)). A plain-HTTP install on your LAN works too: its cookies just aren't `Secure`.

Routed this way, the frontend's nginx is the backend's one trusted proxy hop (`TRUST_PROXY: 1`). nginx takes the client address from your proxy's `X-Forwarded-For` when the proxy's address is in `TRUSTED_PROXIES` (the examples list the private and loopback ranges; see [Reverse proxy](configuration.md#reverse-proxy)) and passes it on, so rate limits and session IPs are per client. Have your proxy set `X-Forwarded-For` (Caddy, Traefik and ingress-nginx do). The examples publish port 5173 on `127.0.0.1` for a proxy on the same host. If clients reach port 5173 directly instead, remove `TRUSTED_PROXIES`: a client that reaches it from a trusted address could spoof its IP. You can also route `/api` and `/socket.io` straight to the backend (port 3000), as in the diagram above. Keep `TRUST_PROXY` equal to the real number of hops. The examples bind the backend to `127.0.0.1` so that only a proxy on the same host can reach it. Never publish port 3000 beyond that: a client that reaches the backend directly can spoof its IP. See [Reverse proxy](configuration.md#reverse-proxy).

#### Large uploads behind your own proxy

The largest attachment is the instance's **Max file size** (admin settings): 1 GB by default, 2047 MB at most. The bundled frontend nginx and the Helm chart's ingress annotations already allow the maximum, so only a proxy of your own needs setting up.

Uploads (`POST /api/file-upload`) can take a long time on a slow connection. The backend allows 2 hours for a whole request and drops one that sends nothing for 2 minutes. A proxy in front must not be stricter, and should pass the body on as it arrives, so that an expired sign-in is refused at once instead of after the whole file:

- **Caddy**: the `Caddyfile` above needs nothing. Caddy streams request bodies and has no body timeout by default; if you set the global `servers > timeouts > read_body` option, allow for your slowest upload.
- **nginx**: in the location that serves uploads, set `client_max_body_size 2048M;` (or anything above your **Max file size**), `proxy_http_version 1.1;`, `proxy_request_buffering off;`, and `proxy_send_timeout` and `proxy_read_timeout` of `10m`.
- **Traefik** (2.11.2 and later, and 3): the entry point cuts any request that takes over 60 seconds to arrive. Raise it, for example `--entryPoints.websecure.transport.respondingTimeouts.readTimeout=2h`. Traefik streams bodies unless you add the Buffering middleware.
- **Nginx Proxy Manager**: add `client_max_body_size 2048M;` and `proxy_request_buffering off;` to the proxy host's advanced settings.
- **A CDN or tunnel** (Cloudflare, for example) may cap request bodies on its own (100 MB on Cloudflare's free plan), whatever the instance allows.
- **ingress-nginx**: see [Ingress](kubernetes.md#ingress).

### Data persistence

Docker Compose uses named volumes for PostgreSQL and Redis data. These persist across container restarts.

- **Back up PostgreSQL** regularly: `docker compose exec -T postgres pg_dump -U semaphore semaphore > backup.sql`
- **Back up uploaded files and clips** too: `docker compose cp backend:/app/backend/uploads ./uploads-backup`
- **Keep your `.env`** with the backups
- **Monitor disk usage** — PostgreSQL and uploads can grow over time

### Resource limits

For production, consider adding resource limits in a `docker-compose.override.yml`:

```yaml
services:
  backend:
    deploy:
      resources:
        limits:
          memory: 1G
  frontend:
    deploy:
      resources:
        limits:
          memory: 512M
```

### Replay capture (replay recorder)

The replay recorder joins a room as a hidden subscriber and writes each H.264 screen share, as received, into chunks on a volume the backend also reads. No LiveKit egress is involved; the recorder copies the H.264 video as received and transcodes only the audio to AAC.

Mount a shared volume into both the recorder and the Semaphore Chat backend:

```yaml
services:
  backend:
    volumes:
      - replay-data:/app/storage/replay-segments
    environment:
      REPLAY_SEGMENTS_PATH: /app/storage/replay-segments
      REPLAY_CLIPS_PATH: /app/backend/uploads/replays  # inside the uploads volume

  recorder:
    image: ghcr.io/semaphore-chat/semaphore-chat-recorder:latest
    environment:
      LIVEKIT_URL: ws://livekit:7880
      LIVEKIT_API_KEY: ${LIVEKIT_API_KEY}
      LIVEKIT_API_SECRET: ${LIVEKIT_API_SECRET}
      REDIS_HOST: redis
      REDIS_PASSWORD: ${REDIS_PASSWORD}
      RECORDER_OUTPUT_PATH: /out
    volumes:
      - replay-data:/out

volumes:
  replay-data:
```

Starting a replay buffer fails with 503 while no recorder runs. Replay records H.264 shares only: a share in another codec answers HTTP 422 `REPLAY_UNSUPPORTED_CODEC`, and the clients show why.

!!! note "LiveKit Cloud"
    The recorder subscribes over the normal WebRTC API, so replay works with LiveKit Cloud as long as the recorder can reach it and share the replay volume with the backend.

### Dynamic IP support

If your server has a dynamic public IP (common with residential ISPs), voice and video will break when the IP changes. LiveKit resolves its external IP once at startup via STUN and bakes it into WebRTC ICE candidates — there is no periodic re-resolution.

With the bundled LiveKit ("With Caddy" and "Batteries included"), restart it when the IP changes. Pick one:

**A host cron job (recommended).** It runs on the host with your own Docker access, and no container gets the Docker socket. Every 5 minutes, from the directory with your `docker-compose.yml`:

```bash
( crontab -l 2>/dev/null; echo '*/5 * * * * cd /path/to/semaphore-chat && ip=$(curl -fsS --max-time 10 https://api.ipify.org) && [ -n "$ip" ] && [ "$ip" != "$(cat .public-ip 2>/dev/null)" ] && echo "$ip" > .public-ip && docker compose restart livekit' ) | crontab -
```

**Or the watcher container (opt-in).** Download the script and add this service to your `docker-compose.yml`:

```bash
mkdir -p scripts
curl -fsSL https://raw.githubusercontent.com/semaphore-chat/semaphore-chat/main/scripts/livekit-ip-watcher.sh -o scripts/livekit-ip-watcher.sh
```

```yaml
  livekit-ip-watcher:
    # Pinned by digest: this container can control Docker (see the warning)
    image: curlimages/curl:8.23.0@sha256:3fb7e13e5d179a845c97d78204f3f1064d1907037f26a3ebf91710571151fd93
    restart: unless-stopped
    command: sh /scripts/livekit-ip-watcher.sh
    environment:
      CHECK_INTERVAL: 300
      LIVEKIT_CONTAINER: livekit
    volumes:
      - ./scripts/livekit-ip-watcher.sh:/scripts/livekit-ip-watcher.sh:ro
      - /var/run/docker.sock:/var/run/docker.sock
    depends_on:
      livekit:
        condition: service_started
```

!!! danger "The Docker socket is root on the host"
    A container with `/var/run/docker.sock` can start privileged containers and take over the host. Read the script before you run it, keep the image pinned by digest as above (a moved tag can't swap the code), and prefer the cron job when you can.

If you're using the "Bring your own LiveKit" setup with a self-hosted LiveKit server, you'll need to handle IP changes on your LiveKit server separately.

## Updating

1. Read the release's entry in the [changelog](https://github.com/semaphore-chat/semaphore-chat/blob/main/CHANGELOG.md), especially **Breaking changes / upgrade checklist**. Compose files don't update themselves: new settings have to be added to yours.
2. [Back up](#data-persistence) the database.
3. Update the server:

    ```bash
    docker compose pull
    docker compose up -d
    ```

4. Then update the apps (they offer it themselves).

The database schema is updated when the backend starts. Keep your `postgres` image's major version: a data volume doesn't start on another one.

### Coming to 0.18.0

Add `VAPID_SUBJECT: ${VAPID_SUBJECT:-https://${HOST}}` under the backend's `environment` (for iPhone notifications), and if you run your own reverse proxy, raise its [request body limit](#large-uploads-behind-your-own-proxy).

### Saved clips from an older copy of these examples

Earlier versions of these examples had no `REPLAY_CLIPS_PATH` line, so saved clips were written outside the uploads volume and are lost when the backend container is recreated (which updating does). If your file has `REPLAY_SEGMENTS_PATH` but no `REPLAY_CLIPS_PATH`, do this **before** `docker compose pull` and `up`:

1. `docker compose cp backend:/app/uploads/replays ./clips-backup`
2. Add a volume for them: under the backend's `volumes` add `- clips:/app/uploads`, and under the top-level `volumes` add `clips:`.
3. `docker compose up -d`
4. `docker compose cp ./clips-backup/. backend:/app/uploads/replays`
5. `docker compose exec -u root backend chown -R nestjs:nodejs /app/uploads`

Adding `REPLAY_CLIPS_PATH` to such an install only affects new clips: clips already saved are looked up where they were written.

## Troubleshooting

### Database connection errors

If containers fail to connect to PostgreSQL, ensure the `postgres` service is healthy:

```bash
docker compose ps
docker compose logs postgres
```

### "Port already in use"

Check what's using the port and stop it:

```bash
lsof -i :3000  # Backend
lsof -i :5173  # Frontend
lsof -i :7880  # LiveKit
```

### LiveKit exits immediately

Check the logs:

```bash
docker compose logs livekit
```

Common causes:

- **Replay stops when an older client joins a small call** — set `video.codec_regression_threshold: 1` in `LIVEKIT_CONFIG` (the examples above do). LiveKit's `video.codec_regression_threshold` (default 5) makes the server switch a share to its backup codec for every subscriber, the replay recorder included, when a viewer that can't decode H.264 joins a room with fewer participants than the threshold. Screen shares are published in H.264 with a VP8 backup, so with the default a single older client in a small call turns the rest of that share into VP8 and its replay stops. `1` keeps H.264 for everyone else and sends VP8 only to the viewers that need it.
- **"secret is too short"** — The API secret in the `LIVEKIT_CONFIG` keys section and in the backend's `LIVEKIT_API_SECRET` must be at least 32 characters. Both values must match.
- **"api_key is required to use webhooks"** — The `webhook` section in `LIVEKIT_CONFIG` needs an `api_key` field matching one of the keys defined in the `keys` section.

### Containers won't start

Read the logs first: the backend names the setting it refuses.

```bash
docker compose ps
docker compose logs backend
```

Don't use `docker compose down -v` to fix a start-up problem: it deletes all your data.

## Next steps

- [Configuration](configuration.md) — Full environment variable reference
- [First Run](first-run.md) — Run the setup wizard (with the setup token from the backend log), then create communities and channels
- [Kubernetes](kubernetes.md) — Deploy to a Kubernetes cluster
