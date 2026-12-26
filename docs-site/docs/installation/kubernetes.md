# Kubernetes

Deploy Semaphore Chat to a Kubernetes cluster using the official Helm chart.

## Architecture

```mermaid
graph LR
    Client[Browser] --> Ingress[NGINX Ingress]
    Ingress -->|/| Frontend[Frontend<br/>React + Nginx]
    Ingress -->|/api, /socket.io| Backend[Backend<br/>NestJS]
    Backend --> PostgreSQL[(PostgreSQL)]
    Backend --> Redis[(Redis)]
    Backend --> LiveKit[LiveKit Server]
    Backend --> FileStorage[(File Storage<br/>PVC)]
```

| Component | Replicas | Description |
|-----------|----------|-------------|
| **Backend** | 1 (default), 2+ requires shared file storage | NestJS API server + Socket.IO WebSocket server |
| **Frontend** | 2+ | Static React app served via nginx |
| **PostgreSQL** | 1+ | Database — bundled or external |
| **Redis** | 1 | Cache and Socket.IO adapter — bundled or external |
| **LiveKit** | external | Voice/video media server ([Cloud](https://cloud.livekit.io/) or [self-hosted](https://docs.livekit.io/home/self-hosting/deployment/)) |

## Prerequisites

- **Kubernetes** (v1.24+) — managed (GKE, EKS, AKS) or self-hosted (k3s, kubeadm)
- **Helm** (v3.8+)
- **kubectl** configured for your cluster
- **NGINX Ingress Controller**
- **LiveKit** — [LiveKit Cloud](https://cloud.livekit.io/) or a [self-hosted server](https://docs.livekit.io/home/self-hosting/deployment/)

Optional: **cert-manager** for automatic TLS, **metrics-server** for autoscaling.

## Quick start

### 1. Generate secrets

```bash
export JWT_SECRET=$(openssl rand -base64 64 | tr -d '\n')
export JWT_REFRESH_SECRET=$(openssl rand -base64 64 | tr -d '\n')
export POSTGRES_PASSWORD=$(openssl rand -hex 24)
export REDIS_PASSWORD=$(openssl rand -hex 24)
```

The chart refuses to render (`helm install`/`upgrade` fails before changing anything) when a JWT or LiveKit secret is empty, a placeholder (`CHANGE-ME-...`, `your-...`), shorter than 32 characters, or the two JWT secrets are equal, and when the bundled PostgreSQL or Redis password is empty or the old default. The chart doesn't generate secrets: a value generated at render time would change on every `helm template`/GitOps sync and sign everyone out.

### 2. Install the chart

The simplest install uses bundled PostgreSQL and Redis. Put your domain in a values file (a `--set ingress.hosts[0].host=...` would drop the chart's paths, so use a file):

```yaml title="values.yaml"
ingress:
  hosts:
    - host: semaphore.yourdomain.com
      paths:
        - { path: /, pathType: Prefix, service: frontend }
        - { path: /api, pathType: Prefix, service: backend }
        - { path: /socket.io, pathType: Prefix, service: backend }
```

```bash
helm install semaphore-chat oci://ghcr.io/semaphore-chat/semaphore-chat/charts/semaphore-chat \
  --values values.yaml \
  --set secrets.jwtSecret="$JWT_SECRET" \
  --set secrets.jwtRefreshSecret="$JWT_REFRESH_SECRET" \
  --set postgresql.auth.password="$POSTGRES_PASSWORD" \
  --set redis.auth.password="$REDIS_PASSWORD" \
  --set livekit.url=wss://your-livekit-server.com \
  --set livekit.apiKey="$LIVEKIT_API_KEY" \
  --set livekit.apiSecret="$LIVEKIT_API_SECRET" \
  --namespace semaphore-chat \
  --create-namespace
```

Leave the three `livekit` lines out to run without voice and video. The example turns on no TLS: add `ingress.tls` as in the values file below.

### 3. Verify

```bash
kubectl get pods -n semaphore-chat --watch
```

Wait for all pods to show `Running`, then visit your domain. The setup wizard asks for the setup token that the backend prints in its log: `kubectl logs -l app.kubernetes.io/component=backend --tail=-1 | grep "Setup token:"` (see [First Run](first-run.md)).

## Configuration

For anything beyond the quick start, create a values file:

```bash
helm install semaphore-chat oci://ghcr.io/semaphore-chat/semaphore-chat/charts/semaphore-chat \
  --values custom-values.yaml \
  --namespace semaphore-chat \
  --create-namespace
```

### Minimal values file

```yaml title="custom-values.yaml"
# --- Images ---
backend:
  image:
    repository: ghcr.io/semaphore-chat/semaphore-chat-backend
    tag: ""   # empty = the chart's version; pin e.g. "0.18.0" to override

frontend:
  image:
    repository: ghcr.io/semaphore-chat/semaphore-chat-frontend
    tag: ""   # empty = the chart's version; pin e.g. "0.18.0" to override

# --- Secrets ---
secrets:
  jwtSecret: ""      # Set via --set or use existingSecret
  jwtRefreshSecret: ""

# --- LiveKit (optional: all three or none) ---
livekit:
  url: "wss://your-livekit-server.com"
  apiKey: ""      # your LiveKit server's key
  apiSecret: ""   # its secret, 32+ characters

# --- Ingress ---
ingress:
  enabled: true
  className: nginx
  hosts:
    - host: semaphore.yourdomain.com
      paths:
        - path: /
          pathType: Prefix
          service: frontend
        - path: /api
          pathType: Prefix
          service: backend
        - path: /socket.io
          pathType: Prefix
          service: backend
  tls:
    mode: cert-manager
    certManager:
      issuer: letsencrypt-prod

# --- Data stores (bundled by default) ---
postgresql:
  bundled: true

redis:
  bundled: true
```

### Ingress

The chart configures path-based routing through an NGINX ingress with annotations for WebSocket support (long timeouts, sticky sessions, upgrade headers). Three routes are defined:

| Path | Routes to | Purpose |
|------|-----------|---------|
| `/` | Frontend | Static React app |
| `/api` | Backend | REST API |
| `/socket.io` | Backend | WebSocket real-time events |

**Uploads:** when `ingress.className` contains `nginx`, the chart adds a second Ingress (`<release>-semaphore-chat-upload`, the exact path `/api/file-upload`) with `nginx.ingress.kubernetes.io/proxy-request-buffering: "off"`, so a large upload streams to the backend and an expired sign-in is refused before the file is sent. It copies `ingress.annotations`, except that its `proxy-body-size` is `ingress.uploadBodySize` (`2048m`); the main Ingress keeps the `512m` of the annotations. With another ingress controller, make sure it does not cut requests that take long to arrive (Traefik does after 60 seconds by default: `respondingTimeouts.readTimeout`), allows bodies of 2048 MB (or at least your **Max file size**), and does not buffer them. See [Large uploads behind your own proxy](docker-compose.md#large-uploads-behind-your-own-proxy).

**TLS modes:**

```yaml
# Automatic with cert-manager (recommended)
tls:
  mode: cert-manager
  certManager:
    issuer: letsencrypt-prod

# Existing TLS secret
tls:
  mode: manual
  secretName: my-tls-secret

# No TLS (dev only)
tls:
  mode: "none"
```

### PostgreSQL

The chart bundles a Bitnami PostgreSQL instance by default. For production, consider running PostgreSQL externally for more control:

=== "Bundled (default)"

    ```yaml
    postgresql:
      bundled: true
      auth:
        password: ""  # required: openssl rand -hex 24
      persistence:
        size: 50Gi
    ```

=== "External"

    ```yaml
    postgresql:
      bundled: false
      external:
        uri: "postgresql://user:password@postgres-host:5432/semaphore"
    ```

    The chart keeps `DATABASE_URL` in a Secret (`<release>-database`, created as a pre-install/pre-upgrade hook so the migration job can read it; Helm leaves hook resources behind on uninstall, so delete it by hand then), never in the backend ConfigMap. To keep the URI out of your values, point `postgresql.external.existingSecret` at a Secret holding it (key `DATABASE_URL`, or set `existingSecretKey`). An external database with neither set reads `DATABASE_URL` from `secrets.existingSecret`.

### Redis

Same pattern — bundled or external:

=== "Bundled (default)"

    ```yaml
    redis:
      bundled: true
      auth:
        password: ""  # required: openssl rand -hex 24
      master:
        persistence:
          size: 10Gi
    ```

=== "External"

    ```yaml
    redis:
      bundled: false
      external:
        host: "redis.example.com"
        port: 6379
        password: "your-redis-password"
    ```

### LiveKit

Semaphore Chat requires a LiveKit server for voice and video. The chart doesn't bundle LiveKit — use [LiveKit Cloud](https://cloud.livekit.io/) or a [self-hosted deployment](https://docs.livekit.io/home/self-hosting/deployment/).

!!! warning "LiveKit server 1.7 or later required"
    Semaphore Chat needs LiveKit server **1.7+** (LiveKit Cloud is always current; the `livekit/livekit-server:v1.14.1` image the Compose examples pin qualifies). It relies on participant attributes, which older servers don't support, to end a user's voice access when they log out, their session is revoked, their password changes, or they are banned or deleted. With an older server, someone who just logged in again after a password change can be removed from voice as if they were using an old token.

!!! warning "Running your own LiveKit? Upgrade to 1.14.1"
    LiveKit [1.14.0](https://github.com/livekit/livekit/releases/tag/v1.14.0) is a security release and [1.14.1](https://github.com/livekit/livekit/releases/tag/v1.14.1) is its follow-up. Move your server to v1.14.1 or later. Older servers still work with Semaphore Chat, but lack those fixes.

```yaml
livekit:
  url: "wss://your-livekit-server.com"
  apiKey: "<your LiveKit key>"
  apiSecret: "<its secret, 32+ characters>"
```

Configure your LiveKit server to send webhooks to `https://your-domain.com/api/livekit/webhook` for voice presence tracking:

```yaml
webhook:
  # Must match the backend's LIVEKIT_API_KEY — LiveKit signs webhook payloads
  # with it, and the backend verifies them with the same API key/secret pair.
  api_key: your-api-key
  urls:
    - https://your-domain.com/api/livekit/webhook
```

!!! warning "Don't skip the webhook"
    Without `webhook.urls` the backend is never told who joined or left a voice channel:

    - **Voice presence** falls back to the REST endpoints plus the client heartbeat — the sidebar can show someone in a channel after they've gone (until the TTL expires) and miss someone who joined.
    - The **`participant_joined` revocation safety net is lost.** LiveKit tokens last an hour and can't be revoked, so a banned or deleted user, or someone whose password changed, could rejoin voice with a token they already had. The webhook is what removes them immediately; without it that user stays in the call. See [Voice access revocation](../architecture/backend.md#voice-access-revocation).

    The endpoint itself lives at `POST /api/livekit/webhook` and verifies the signature with `LIVEKIT_API_KEY`/`LIVEKIT_API_SECRET` — there is no separate webhook secret.

!!! warning "Replay needs `video.codec_regression_threshold: 1`"
    Set this in your LiveKit server's config:

    ```yaml
    video:
      codec_regression_threshold: 1
    ```

    LiveKit's `video.codec_regression_threshold` (default 5) makes the server switch a share to its backup codec for every subscriber, the replay recorder included, when a viewer that can't decode H.264 joins a room with fewer participants than the threshold. Screen shares are published in H.264 with a VP8 backup, so with the default a single older client in a small call turns the rest of that share into VP8 and its replay stops. `1` keeps H.264 for everyone else and sends VP8 only to the viewers that need it.

!!! tip "Users on restricted networks can't join voice"
    Direct WebRTC uses UDP 7882 (and TCP 7881). If some users are behind firewalls that only allow 80/443, enable LiveKit's built-in TURN server. Its relay ports need no exposing. See [TURN behind a reverse proxy](livekit-turn.md).

!!! note "Replay capture with LiveKit Cloud"
    Replay needs the replay recorder (`recorder.enabled`) and a volume shared with the backend. LiveKit Cloud needs no other change: the recorder subscribes over the normal WebRTC API.

### LiveKit networking

The chart doesn't bundle LiveKit, so this is what your LiveKit deployment (LiveKit's own Helm chart, or your manifests) has to get right. Only LiveKit's signaling port belongs behind the ingress; its media ports must be reachable directly.

| Port | Protocol | Exposed | Purpose |
|------|----------|---------|---------|
| `7880` | TCP | via ingress/LB | Signaling and the HTTP API (top-level `port`, default `7880`). TLS-terminated by the ingress; the browser and the backend both use the `wss://` URL. |
| `7881` | TCP | direct | ICE/TCP (`rtc.tcp_port`) — the fallback when a client can't use UDP. Must reach the pod directly: it can't sit behind the ingress or a TLS-terminating proxy, because the transport is already end-to-end encrypted. |
| `7882` | UDP | direct | The single-port UDP mux (`rtc.udp_port`): all WebRTC media for every client on one UDP port. |

Both media ports must work: a client whose UDP is blocked falls back to TCP `7881`, and one with UDP and TCP both blocked needs TURN/TLS on 443 — the last resort, below. Setting `rtc.udp_port` **replaces** `rtc.port_range_start`/`rtc.port_range_end` (the range is ignored when the mux is set), so you open one UDP port instead of a thousand. LiveKit's own [ports and firewall reference](https://docs.livekit.io/transport/self-hosting/ports-firewall/) covers the same list.

!!! warning "Preserve the client's source IP"
    The single-port UDP mux tells connections apart by source address. Anything that rewrites it — SNAT, or a Service with the default `externalTrafficPolicy: Cluster` — makes several clients look like one address, and their ICE connections collide: calls connect and then drop.

    - **`LoadBalancer` Service** — set `externalTrafficPolicy: Local`. The default `Cluster` sends each packet from the node the LB picked, through kube-proxy, replacing the source address with the node's; `Local` delivers it to a LiveKit pod on the receiving node and keeps the real client address. The trade-off: a node without a LiveKit pod drops the packet, so pin LiveKit to the nodes the LoadBalancer targets.
    - **`hostNetwork: true`** — the pod binds the node's ports directly, so there is no Service or kube-proxy in the media path and the source address is preserved with nothing to configure. Costs: run one LiveKit per node that clients reach (node selector/affinity, or a DaemonSet) and open `7881`/`7882` on the node's firewall yourself.

**`use_external_ip` and a changing public IP.** With `rtc.use_external_ip: true` (and no `node_ip`), LiveKit discovers its public address via STUN **once, at startup**, and advertises it in its ICE candidates. If the public address changes while LiveKit keeps running — a new LoadBalancer IP, a re-NATed floating IP — the candidates go stale and calls keep failing until the pod restarts. Restart LiveKit on an address change (a CronJob or operator watching the LoadBalancer address); the Docker Compose stack ships an `livekit-ip-watcher` sidecar for exactly this. A static address needs nothing.

**Test the fallback paths.** The direct path nearly always works, which is how the fallbacks quietly stay broken. On a real call:

1. **Direct.** Open `chrome://webrtc-internals`, select the peer connection and find its selected candidate pair: it should be a `host` or `srflx` candidate on UDP `7882`.
2. **TCP fallback.** Relaunch Chrome with `--force-webrtc-ip-handling-policy=disable_non_proxied_udp` — the WebRTC IP handling policy "disable non-proxied UDP", the same value used by the `WebRtcIPHandlingPolicy` enterprise policy — so it won't use direct UDP. The pair should fall to TCP `7881` on the LiveKit host. Still on UDP means the flag didn't apply; never connecting means `7881` isn't reachable. (Chrome only; on Firefox block inbound UDP 7882 with a firewall rule instead.)
3. **Relay (TURN/TLS).** With TURN enabled, block UDP `7882` and TCP `7881` for the client: the selected pair must be a `relay` candidate on `turns:turn.example.com:443?transport=tcp`. If no relay candidate ever appears, TURN itself is misconfigured — see the [TURN page's Verify section](livekit-turn.md#verify).
4. **Close the loop.** `kubectl get svc -n <namespace> <livekit-service>` should show `7881` and `7882`, at the address your clients resolve. A client that only ever connects over `7881` usually means the UDP port isn't reachable from outside.

!!! tip "TURN is opt-in"
    TURN/TLS on 443 is the last resort, for clients that allow nothing but HTTPS. Enable it in the LiveKit config; the relay ports need no Service entries. The full walkthrough is in [TURN behind a reverse proxy](livekit-turn.md), including the `turnLoadbalancer` Service the LiveKit chart exposes (only `443` → `tls_port` by default).

### File storage

User-uploaded files (avatars, attachments) live on a PVC. `fileStorage.enabled` defaults to `true`, and the PVC's `accessMode` is chosen automatically from `fileStorage.accessMode` (default `""` = auto): `ReadWriteOnce` when the backend can only ever run 1 pod (`backend.replicaCount: 1`, the default, with autoscaling disabled or capped at `maxReplicas: 1`), and `ReadWriteMany` once the backend can scale beyond 1 pod (fixed `replicaCount > 1`, or HPA with `maxReplicas > 1`). `ReadWriteOnce` works with any storage class, including the RWO-only provisioners most clusters default to (EBS, GCP PD, Azure Disk, local-path, minikube hostpath) — this is why the default single-replica install works out of the box without any RWX storage.

To run more than one backend replica, point `fileStorage` at a `ReadWriteMany`-capable storage class or NFS export — the chart will auto-select `ReadWriteMany` once it detects more than one potential replica:

```yaml
backend:
  replicaCount: 2

fileStorage:
  enabled: true
  size: 100Gi
  storageClassName: "your-rwx-storage-class"  # e.g., EFS, AzureFile, NFS
```

You can also set `fileStorage.accessMode` explicitly (`"ReadWriteOnce"` or `"ReadWriteMany"`) to override auto-detection.

!!! warning "PVC accessModes are immutable"
    Kubernetes does not allow changing a PVC's `accessModes` after creation. If you're upgrading an existing release, keep `fileStorage.accessMode` set to whatever the PVC was already created with (older chart versions always used `ReadWriteMany`) — don't rely on auto-detection to change it. To actually switch modes, delete and let Helm recreate the PVC (this destroys any files that only lived there).

If you set `fileStorage.enabled: false`, an ephemeral `emptyDir` is used and files are lost on pod restart. The chart refuses to render if you combine this with a backend that can scale beyond 1 replica (`backend.replicaCount` or HPA `maxReplicas` `> 1`), since uploads would 404 on the other pods. Set `fileStorage.allowEphemeral: true` to explicitly accept that risk instead, or — better — enable S3 object storage below, which removes the requirement entirely. Similarly, the chart refuses to render if `fileStorage.accessMode` is explicitly forced to `ReadWriteOnce` while the backend can scale beyond 1 replica, since only one pod could mount the volume.

### S3 object storage

As an alternative to the RWX-capable PVC above, the backend can write uploads directly to S3 (or an S3-compatible provider — MinIO, Cloudflare R2, Backblaze B2, etc.). This is the simplest way to run more than one backend replica: S3 uploads need no shared filesystem, so the RWX/NFS requirement in [File storage](#file-storage) doesn't apply.

```yaml
fileStorage:
  # Set false once no files remain from a previous STORAGE_TYPE=LOCAL
  # deployment — see the mixed-mode note below. Leave true while migrating.
  enabled: false

  s3:
    enabled: true
    bucket: "my-semaphore-uploads"
    region: "us-east-1"
    # endpoint: "https://minio.example.com"  # only for S3-compatible providers
    # forcePathStyle: true                   # most self-hosted providers (e.g. MinIO) need this

    # Preferred: reference a pre-created Secret instead of putting credentials
    # in values (keeps them out of `helm get values` / release history).
    existingSecret: "my-s3-credentials"
    existingSecretAccessKeyIdKey: "S3_ACCESS_KEY_ID"       # key within the secret
    existingSecretSecretAccessKeyKey: "S3_SECRET_ACCESS_KEY"
```

Without `existingSecret`, set `fileStorage.s3.accessKeyId` and `fileStorage.s3.secretAccessKey` inline instead — the chart renders them into a Secret it manages (`<release>-s3-secret`):

```yaml
fileStorage:
  s3:
    enabled: true
    bucket: "my-semaphore-uploads"
    region: "us-east-1"
    accessKeyId: "AKIA..."
    secretAccessKey: "..."
```

`fileStorage.s3.bucket`, `region`, and credentials (via one of the two routes above) are required when `s3.enabled: true` — the chart fails to render with a descriptive error if any are missing, mirroring the backend's own `STORAGE_TYPE=S3` validation.

!!! note "Mixed mode: S3 plus the local PVC"
    `fileStorage.enabled` and `fileStorage.s3.enabled` are independent switches. If both are `true`, the uploads PVC stays mounted alongside S3 — this is "mixed mode," for files that were uploaded while `STORAGE_TYPE=LOCAL` was active before you switched to S3. New uploads go to S3, but pre-existing local files keep being served from the PVC, so the PVC's `accessMode`/RWX requirements (and the render-time guard) still apply to it at more than one backend replica. Once no LOCAL-storage files remain, set `fileStorage.enabled: false` to drop the PVC (and its RWX requirement) entirely — at that point the backend can scale to any replica count with no shared storage of any kind.

### Optional feature environment variables

Optional backend features new in v0.4.0 — Giphy GIF search, SMTP password reset, and background-job tuning — are configured via plain environment variables with no dedicated chart values. Set them with `backend.extraEnv`, added to the chart in this release, which accepts full Kubernetes `EnvVar` objects:

```yaml
backend:
  extraEnv:
    - name: PUBLIC_APP_URL
      value: "https://semaphore.yourdomain.com"
    - name: SMTP_HOST
      value: "smtp.example.com"
    - name: SMTP_FROM
      value: "Semaphore Chat <noreply@yourdomain.com>"
    - name: GIPHY_API_KEY
      valueFrom:
        secretKeyRef:
          name: my-semaphore-secrets
          key: GIPHY_API_KEY
    - name: SMTP_USER
      valueFrom:
        secretKeyRef:
          name: my-semaphore-secrets
          key: SMTP_USER
    - name: SMTP_PASS
      valueFrom:
        secretKeyRef:
          name: my-semaphore-secrets
          key: SMTP_PASS
```

!!! note "Using secrets.existingSecret instead"
    If you use `secrets.existingSecret` (see [Secrets management](#secrets-management)), extra keys added to that same Secret are injected automatically — the backend loads it via `envFrom.secretRef`, so no `extraEnv` entry is needed for values that already live there.

See [Configuration](configuration.md) for the full backend environment variable reference.

### Replay storage (replay recorder)

The replay recorder and the Semaphore Chat backend share a storage volume for the H.264 chunks. Both pods must be able to read and write the same path. Enable a `ReadWriteMany` PVC and the recorder:

```yaml
replayStorage:
  enabled: true
  size: 50Gi
  storageClassName: "your-rwx-storage-class"  # must be ReadWriteMany (e.g., EFS, AzureFile, NFS)

recorder:
  enabled: true
```

The chart mounts the volume at the backend's `REPLAY_SEGMENTS_PATH` and at the recorder's `RECORDER_OUTPUT_PATH`. Replay records H.264 shares only; a share in another codec answers HTTP 422 `REPLAY_UNSUPPORTED_CODEC`.

Both are off by default: the chart cannot choose an RWX storage class, and most clusters' default class is ReadWriteOnce. Replay works only once you enable `replayStorage` and `recorder` together and point them at storage that supports ReadWriteMany.

### Secrets management

By default the chart creates a Kubernetes Secret from the values you provide. For production, use an external secret manager:

```yaml
secrets:
  existingSecret: "my-pre-created-secret"  # Helm won't create its own
```

The secret must contain: `JWT_SECRET`, `JWT_REFRESH_SECRET`, `LIVEKIT_API_SECRET`, and `REDIS_PASSWORD` (if using Redis auth).

### Network policies

`networkPolicy.enabled=true` adds ingress-only NetworkPolicies: the backend and frontend accept traffic from the ingress controller's namespace (`networkPolicy.ingressController.namespaceSelector`, default `kubernetes.io/metadata.name: ingress-nginx`), the backend also from the frontend and any `networkPolicy.extraBackendFrom` peers (Prometheus, or LiveKit's webhook if it doesn't come through the ingress), and the bundled PostgreSQL and Redis only from the backend. Egress isn't restricted.

NetworkPolicies add up, and the Bitnami PostgreSQL and Redis subcharts render their own, which admit every pod by default. To actually restrict the databases, also set `postgresql.primary.networkPolicy.allowExternal=false` and `redis.networkPolicy.allowExternal=false` (the install notes remind you).

S3 credentials use a separate `fileStorage.s3.existingSecret` (see [S3 object storage](#s3-object-storage)) rather than this one, so you can manage/rotate them independently.

### Resources and autoscaling

!!! note "File storage required for multiple backend replicas"
    Scaling the backend beyond 1 potential replica (fixed `replicaCount`, or HPA `maxReplicas` — not `minReplicas`, since the HPA can scale up to `maxReplicas` at any time) requires EITHER `fileStorage.enabled: true` with a `ReadWriteMany` accessMode and an RWX-capable backend, OR `fileStorage.s3.enabled: true` (with `fileStorage.enabled: false`, once no local files remain) — see [File storage](#file-storage) and [S3 object storage](#s3-object-storage). The chart fails to render otherwise.

```yaml
backend:
  resources:
    requests: { cpu: 250m, memory: 512Mi }
    limits: { cpu: 1000m, memory: 1Gi }
  autoscaling:
    enabled: true
    minReplicas: 2
    maxReplicas: 10
    targetCPUUtilizationPercentage: 70

frontend:
  resources:
    requests: { cpu: 100m, memory: 128Mi }
    limits: { cpu: 500m, memory: 256Mi }
  autoscaling:
    enabled: true
    minReplicas: 2
    maxReplicas: 5
```

## Operations

### Upgrading

Read the [changelog](https://github.com/semaphore-chat/semaphore-chat/blob/main/CHANGELOG.md) and back up the database first. The chart's version is the app's version:

```bash
helm upgrade semaphore-chat oci://ghcr.io/semaphore-chat/semaphore-chat/charts/semaphore-chat \
  --version 0.18.0 \
  --values values.yaml \
  --namespace semaphore-chat
```

Pass the same secrets as at install (or keep them in your values file or an `existingSecret`).

### Rollback

```bash
helm history semaphore-chat -n semaphore-chat
helm rollback semaphore-chat -n semaphore-chat        # previous version
helm rollback semaphore-chat 2 -n semaphore-chat      # specific revision
```

### Backup PostgreSQL

```bash
kubectl exec -n semaphore-chat semaphore-chat-postgresql-0 -- \
  pg_dump -U semaphore semaphore | gzip > backup.sql.gz
```

### Restore PostgreSQL

```bash
gunzip -c backup.sql.gz | kubectl exec -i -n semaphore-chat semaphore-chat-postgresql-0 -- \
  psql -U semaphore semaphore
```

### Logs

```bash
kubectl logs -n semaphore-chat -l app.kubernetes.io/component=backend -f
kubectl logs -n semaphore-chat -l app.kubernetes.io/component=frontend -f
```

## Troubleshooting

For WebSocket and LiveKit connectivity issues, see the dedicated [WebSocket Troubleshooting](../operations/websocket-troubleshooting.md) guide.

### Pods stuck in Pending

```bash
kubectl describe pod -n semaphore-chat <pod-name>
```

Common causes: insufficient resources, PVC not bound, image pull errors.

### Database connection errors

```bash
kubectl get pods -n semaphore-chat -l app.kubernetes.io/name=postgresql
kubectl logs -n semaphore-chat -l app.kubernetes.io/component=backend --tail=100
```

### Ingress not working

```bash
kubectl describe ingress -n semaphore-chat
kubectl logs -n ingress-nginx -l app.kubernetes.io/component=controller
```

## Production checklist

- [ ] All default passwords and secrets changed
- [ ] TLS enabled via cert-manager or manual secret
- [ ] Resource limits and autoscaling configured
- [ ] External PostgreSQL with authentication (recommended over bundled)
- [ ] External Redis with authentication
- [ ] `ReadWriteMany` PVC for file storage, or `fileStorage.s3.enabled: true` for S3 object storage
- [ ] LiveKit webhook URL configured
- [ ] Monitoring and alerting in place
- [ ] Backup strategy for PostgreSQL
- [ ] DNS configured for your domain
