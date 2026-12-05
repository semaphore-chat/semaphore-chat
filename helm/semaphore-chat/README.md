# Semaphore Chat Helm Chart

A production-ready Helm chart for deploying Semaphore Chat - a self-hosted voice and text chat application with video calling support.

## Prerequisites

- Kubernetes 1.24+
- Helm 3.8+ (for OCI registry support)
- NGINX Ingress Controller (if using ingress)
- LiveKit server (external)
- Optional: cert-manager (for automatic TLS)

## Quick Start

### Install with Default Configuration

This will deploy Semaphore Chat with bundled PostgreSQL and Redis:

```bash
helm install semaphore-chat oci://ghcr.io/semaphore-chat/semaphore-chat/charts/semaphore-chat \
  --set ingress.hosts[0].host=semaphore.local \
  --set livekit.url=wss://your-livekit-server.com \
  --set livekit.apiKey="$LIVEKIT_API_KEY" \
  --set livekit.apiSecret="$LIVEKIT_API_SECRET" \
  --set secrets.jwtSecret="$(openssl rand -base64 32)" \
  --set secrets.jwtRefreshSecret="$(openssl rand -base64 32)" \
  --set postgresql.auth.password="$(openssl rand -hex 24)" \
  --set redis.auth.password="$(openssl rand -hex 24)"
```

The chart refuses to render with an empty, placeholder (`CHANGE-ME-...`, `your-...`) or shorter-than-32-character JWT or LiveKit secret, equal JWT secrets, or an empty/default bundled PostgreSQL or Redis password. Keep the values you install with (a values file or a Secret via `secrets.existingSecret`): every upgrade needs the same ones.

### Upgrade an Existing Release

```bash
helm upgrade semaphore-chat oci://ghcr.io/semaphore-chat/semaphore-chat/charts/semaphore-chat \
  --reuse-values \
  --set backend.image.tag=1.2.3
```

### Uninstall

```bash
helm uninstall semaphore-chat
```

## Configuration

### Image Configuration

| Parameter | Description | Default |
|-----------|-------------|---------|
| `backend.image.repository` | Backend Docker image repository | `ghcr.io/semaphore-chat/semaphore-chat-backend` |
| `backend.image.tag` | Backend image tag | chart `appVersion` |
| `backend.image.pullPolicy` | Image pull policy | `IfNotPresent` |
| `frontend.image.repository` | Frontend Docker image repository | `ghcr.io/semaphore-chat/semaphore-chat-frontend` |
| `frontend.image.tag` | Frontend image tag | chart `appVersion` |
| `global.imagePullSecrets` | Image pull secrets for private registries | `[]` |

### Deployment Configuration

| Parameter | Description | Default |
|-----------|-------------|---------|
| `backend.replicaCount` | Number of backend pods. Scaling beyond `1` requires `fileStorage.enabled=true` on a ReadWriteMany-capable backend (auto-selected) — the chart fails to render otherwise. | `1` |
| `frontend.replicaCount` | Number of frontend pods | `2` |
| `backend.resources` | Backend resource limits/requests | See values.yaml |
| `frontend.resources` | Frontend resource limits/requests | See values.yaml |

### Autoscaling

| Parameter | Description | Default |
|-----------|-------------|---------|
| `backend.autoscaling.enabled` | Enable backend HPA | `false` |
| `backend.autoscaling.minReplicas` | Minimum backend replicas | `2` |
| `backend.autoscaling.maxReplicas` | Maximum backend replicas | `10` |
| `backend.autoscaling.targetCPUUtilizationPercentage` | Target CPU utilization | `70` |

### Ingress Configuration

| Parameter | Description | Default |
|-----------|-------------|---------|
| `ingress.enabled` | Enable ingress | `true` |
| `ingress.className` | Ingress class name | `nginx` |
| `ingress.hosts` | Ingress hostnames and paths | See values.yaml |
| `ingress.tls.mode` | TLS mode: `none`, `cert-manager`, `manual` | `none` |
| `ingress.tls.certManager.issuer` | cert-manager issuer name | `letsencrypt-prod` |
| `ingress.tls.secretName` | Manual TLS secret name | `""` |

### PostgreSQL Configuration

| Parameter | Description | Default |
|-----------|-------------|---------|
| `postgresql.bundled` | Deploy PostgreSQL with chart | `true` |
| `postgresql.auth.username` | PostgreSQL username | `semaphore` |
| `postgresql.auth.password` | PostgreSQL password (required when bundled) | `""` |
| `postgresql.auth.database` | PostgreSQL database name | `semaphore` |
| `postgresql.primary.persistence.size` | PostgreSQL PVC size | `10Gi` |
| `postgresql.external.uri` | External PostgreSQL URI (if bundled=false); rendered into the `<release>-database` Secret | `""` |
| `postgresql.external.existingSecret` | Pre-created Secret holding the URI (takes precedence over `uri`) | `""` |
| `postgresql.external.existingSecretKey` | Key of the URI in that Secret | `DATABASE_URL` |

### Redis Configuration

| Parameter | Description | Default |
|-----------|-------------|---------|
| `redis.bundled` | Deploy Redis with chart | `true` |
| `redis.auth.password` | Redis password (required with `auth.enabled`; rendering fails on empty or the old default) | `""` |
| `redis.master.persistence.size` | Redis PVC size | `8Gi` |
| `redis.external.host` | External Redis host (if bundled=false) | `""` |

### File Storage Configuration

| Parameter | Description | Default |
|-----------|-------------|---------|
| `fileStorage.enabled` | Persist uploads to a PVC instead of ephemeral per-pod disk | `true` |
| `fileStorage.size` | Uploads PVC size | `100Gi` |
| `fileStorage.storageClassName` | Storage class for the uploads PVC | `""` |
| `fileStorage.accessMode` | Uploads PVC access mode. `""` = auto (`ReadWriteOnce` at 1 potential backend replica, `ReadWriteMany` when scaled). Explicit `ReadWriteOnce`/`ReadWriteMany` overrides auto-detection. PVC accessModes are immutable — see NOTES.txt caveat on upgrade. | `""` |
| `fileStorage.nfs.enabled` | Bind the uploads PVC to a self-provisioned NFS PV | `false` |
| `fileStorage.allowEphemeral` | Escape hatch: allow `backend.replicaCount` (or HPA `maxReplicas`) `> 1` with `fileStorage.enabled=false`, accepting data loss | `false` |

> **Note:** running more than one *potential* backend replica (fixed `replicaCount`, or HPA `maxReplicas` — not `minReplicas`) with `fileStorage.enabled=false` causes uploaded files to 404 on other pods and be lost on restart. The chart refuses to render (`helm template`/`helm install` fails) in that combination unless you set `fileStorage.allowEphemeral=true`. Likewise, it refuses to render if `fileStorage.accessMode` is forced to `ReadWriteOnce` while more than one potential replica is configured.

### LiveKit Configuration

| Parameter | Description | Default |
|-----------|-------------|---------|
| `livekit.url` | LiveKit WebSocket URL (voice/video is optional: set all three or none) | `""` |
| `livekit.apiKey` | LiveKit API key | `""` |
| `livekit.apiSecret` | LiveKit API secret. Also verifies incoming webhook signatures, so it must match the key LiveKit signs with (and be ≥ 32 characters, not a placeholder) | `""` |

### Replay buffer

| Parameter | Description | Default |
|-----------|-------------|---------|
| `replayStorage.enabled` | A ReadWriteMany volume for replay segments, shared by the backend and whatever records and encodes | `false` |
| `replay.recording` | `composite`: a LiveKit egress transcodes each screen share live. `passthrough`: the replay recorder writes each share as sent and the replay worker encodes only the clips people make. `passthrough` needs `replayStorage.enabled`, `recorder.enabled` and `replayWorker.enabled` | `composite` |
| `replay.chunkSeconds` | `passthrough`: the recorder's chunk length (10-300) | `30` |
| `replay.encoder` | The worker's clip encoder: `libx264` (CPU, works with the published image), or `h264_nvenc`, `h264_vaapi` or `h264_qsv` (hardware, each needs a derived image, see `replayWorker.image`) | `libx264` |
| `replay.encoderDevice` | The render node for `h264_vaapi` / `h264_qsv` (empty = `/dev/dri/renderD128`) | `""` |
| `replay.x264.preset`, `replay.x264.crf` | libx264 quality | `faster`, `18` |
| `recorder.enabled` | The replay recorder (its own image); see `values.yaml` for its settings | `false` |
| `replayWorker.enabled` | The replay worker: the backend image with `node dist/src/worker.js`, the backend's ConfigMap, only `REDIS_PASSWORD` from its Secret, and the replay volume. Read-only root with an `emptyDir` at `/tmp`. No database, no Service | `false` |
| `replayWorker.image.repository`, `.tag`, `.pullPolicy` | Another image for the worker (empty = the backend's). **Every hardware encoder needs one**: the published image encodes with `libx264` only (its ffmpeg has no NVENC, and it has no VA driver or oneVPL runtime). Build it from the backend image with an NVENC-enabled ffmpeg (`h264_nvenc`), a VA driver for your hardware (`h264_vaapi`), or a VA driver and a oneVPL runtime (`h264_qsv`) | `""` |
| `replayWorker.replicaCount` | Worker replicas (a PodDisruptionBudget is added above 1) | `1` |
| `replayWorker.concurrency` | Clips one replica encodes at once | `1` |
| `replayWorker.resources` | A 60-second clip of a large share takes roughly 15-40 s on 4 cores with libx264 | requests 1 CPU / 1Gi, limits 4 CPU / 2Gi |
| `replayWorker.extraResources` | Extended resources added to requests and limits, for a hardware encoder from a device plugin (e.g. `nvidia.com/gpu: 1`) | `{}` |
| `replayWorker.runtimeClassName` | A RuntimeClass for the encoder (e.g. `nvidia`) | `""` |
| `replayWorker.extraVolumes`, `replayWorker.extraVolumeMounts` | e.g. a hostPath for `/dev/dri` where no device plugin is installed | `[]` |
| `replayWorker.nodeSelector`, `tolerations`, `affinity` | Where the worker runs, e.g. the nodes with the encoder | `{}`, `[]`, `{}` |

The worker encodes one test frame with `replay.encoder` (on
`replay.encoderDevice` for VAAPI/QSV) at start and exits with the reason if
that fails. For NVENC, also set `NVIDIA_DRIVER_CAPABILITIES` to include
`video` (e.g. `compute,video,utility` through `replayWorker.extraEnv`): the
NVIDIA runtime mounts the encode library only then. While no
worker is running, clip requests fail with 503. See
`values-examples/replay-passthrough.yaml`.

### Secrets Configuration

| Parameter | Description | Default |
|-----------|-------------|---------|
| `secrets.jwtSecret` | JWT signing secret (required unless `existingSecret`; 32+ random characters) | `""` |
| `secrets.jwtRefreshSecret` | JWT refresh token secret (required; different from `jwtSecret`) | `""` |
| `secrets.existingSecret` | Use existing Kubernetes secret | `""` |

### Network policies

| Parameter | Description | Default |
|-----------|-------------|---------|
| `networkPolicy.enabled` | Ingress-only NetworkPolicies: backend/frontend from the ingress controller, bundled PostgreSQL/Redis from the backend only. Also set `postgresql.primary.networkPolicy.allowExternal=false` and `redis.networkPolicy.allowExternal=false`, or the Bitnami subcharts' own policies keep admitting every pod | `false` |
| `networkPolicy.ingressController.namespaceSelector` | Namespace of the ingress controller | `kubernetes.io/metadata.name: ingress-nginx` |
| `networkPolicy.extraBackendFrom` | More `from` peers for the backend (Prometheus, LiveKit webhooks) | `[]` |
| `networkPolicy.extraRecorderFrom` | `from` peers for the recorder's metrics port (8090) | `[]` |
| `networkPolicy.recorderEgress.enabled` | Egress policy for the recorder: DNS, the bundled Redis and `recorderEgress.livekit` (required) | `false` |
| `networkPolicy.extraReplayWorkerFrom` | `from` peers for the replay worker (it serves nothing; normally empty) | `[]` |
| `networkPolicy.replayWorkerEgress.enabled` | Egress policy for the replay worker: DNS, the bundled Redis and `replayWorkerEgress.extraEgress` (e.g. an external Redis) | `false` |

## Deployment Scenarios

### Scenario 1: Quick Start (Development)

Everything bundled, minimal configuration:

```bash
helm install semaphore-chat oci://ghcr.io/semaphore-chat/semaphore-chat/charts/semaphore-chat \
  --set ingress.hosts[0].host=semaphore.local \
  --set secrets.jwtSecret="$(openssl rand -base64 32)" \
  --set secrets.jwtRefreshSecret="$(openssl rand -base64 32)" \
  --set postgresql.auth.password="$(openssl rand -hex 24)" \
  --set redis.auth.password="$(openssl rand -hex 24)"
```

Add to `/etc/hosts`:
```
127.0.0.1 semaphore.local
```

Access via port-forward:
```bash
kubectl port-forward svc/semaphore-chat-frontend 8080:5173
```

### Scenario 2: Production with cert-manager

Automatic HTTPS with Let's Encrypt:

```bash
# First, install cert-manager
kubectl apply -f https://github.com/cert-manager/cert-manager/releases/download/v1.14.0/cert-manager.yaml

# Create a ClusterIssuer
kubectl apply -f - <<EOF
apiVersion: cert-manager.io/v1
kind: ClusterIssuer
metadata:
  name: letsencrypt-prod
spec:
  acme:
    server: https://acme-v02.api.letsencrypt.org/directory
    email: your-email@example.com
    privateKeySecretRef:
      name: letsencrypt-prod
    solvers:
    - http01:
        ingress:
          class: nginx
EOF

# Install Semaphore Chat with TLS
helm install semaphore-chat oci://ghcr.io/semaphore-chat/semaphore-chat/charts/semaphore-chat \
  --set ingress.hosts[0].host=semaphore.yourdomain.com \
  --set ingress.tls.mode=cert-manager \
  --set ingress.tls.certManager.enabled=true \
  --set ingress.tls.certManager.issuer=letsencrypt-prod \
  --set livekit.url=wss://livekit.yourdomain.com \
  --set livekit.apiKey=$LIVEKIT_API_KEY \
  --set livekit.apiSecret=$LIVEKIT_API_SECRET \
  --set secrets.jwtSecret="$(openssl rand -base64 32)" \
  --set secrets.jwtRefreshSecret="$(openssl rand -base64 32)" \
  --set backend.autoscaling.enabled=true \
  --set frontend.autoscaling.enabled=true
```

### Scenario 3: External Database & Redis

Use your own managed PostgreSQL and Redis:

```bash
helm install semaphore-chat oci://ghcr.io/semaphore-chat/semaphore-chat/charts/semaphore-chat \
  --set postgresql.bundled=false \
  --set postgresql.external.uri="postgresql://user:pass@postgres.example.com:5432/semaphore" \
  --set redis.bundled=false \
  --set redis.external.host=redis.example.com \
  --set redis.external.port=6379 \
  --set redis.external.password="your-redis-password" \
  --set ingress.hosts[0].host=semaphore.yourdomain.com \
  --set livekit.url=wss://livekit.yourdomain.com \
  --set livekit.apiKey=$LIVEKIT_API_KEY \
  --set livekit.apiSecret=$LIVEKIT_API_SECRET \
  --set secrets.jwtSecret="$(openssl rand -base64 32)" \
  --set secrets.jwtRefreshSecret="$(openssl rand -base64 32)"
```

If the database requires SSL, note that `sslmode=require` in the URI verifies the server certificate. For a self-signed or private-CA certificate, see [`DATABASE_URL` options](https://docs.semaphorechat.app/installation/configuration/#core).

### Scenario 4: Manual TLS Certificates

Bring your own certificates:

```bash
# Create TLS secret
kubectl create secret tls semaphore-tls \
  --cert=path/to/tls.crt \
  --key=path/to/tls.key

# Install with manual TLS
helm install semaphore-chat oci://ghcr.io/semaphore-chat/semaphore-chat/charts/semaphore-chat \
  --set ingress.tls.mode=manual \
  --set ingress.tls.secretName=semaphore-tls \
  --set ingress.hosts[0].host=semaphore.yourdomain.com \
  --set livekit.url=wss://livekit.yourdomain.com \
  --set livekit.apiKey=$LIVEKIT_API_KEY \
  --set livekit.apiSecret=$LIVEKIT_API_SECRET
```

## Managing Secrets

### Using External Secrets

Instead of passing secrets via values, create them manually:

```bash
kubectl create secret generic semaphore-secrets \
  --from-literal=JWT_SECRET="$(openssl rand -base64 32)" \
  --from-literal=JWT_REFRESH_SECRET="$(openssl rand -base64 32)" \
  --from-literal=LIVEKIT_API_SECRET="your-livekit-secret"

helm install semaphore-chat oci://ghcr.io/semaphore-chat/semaphore-chat/charts/semaphore-chat \
  --set secrets.existingSecret=semaphore-secrets \
  --set livekit.apiKey=$LIVEKIT_API_KEY
```

### Generating Strong Secrets

```bash
# Generate random secrets
openssl rand -base64 32
openssl rand -hex 32

# Or use a password manager
```

## Upgrading

### Updating Dependencies

When updating PostgreSQL or Redis subchart versions:

```bash
cd helm/semaphore-chat
helm dependency update
```

### Rolling Updates

Update images with zero downtime:

```bash
helm upgrade semaphore-chat oci://ghcr.io/semaphore-chat/semaphore-chat/charts/semaphore-chat \
  --reuse-values \
  --set backend.image.tag=1.2.3 \
  --set frontend.image.tag=1.2.3
```

## Monitoring

### Check Pod Status

```bash
kubectl get pods -l app.kubernetes.io/instance=semaphore-chat
```

### View Logs

```bash
# Backend logs
kubectl logs -l app.kubernetes.io/component=backend -f

# Frontend logs
kubectl logs -l app.kubernetes.io/component=frontend -f

# PostgreSQL logs
kubectl logs -l app.kubernetes.io/name=postgresql -f
```

### Access PostgreSQL

```bash
kubectl run --namespace default semaphore-chat-postgresql-client --rm --tty -i --restart='Never' \
  --env="PGPASSWORD=$(kubectl get secret --namespace default semaphore-chat-postgresql -o jsonpath="{.data.postgres-password}" | base64 -d)" \
  --image docker.io/bitnami/postgresql:16 --command -- psql -h semaphore-chat-postgresql -U semaphore
```

## Troubleshooting

### Pods Not Starting

```bash
# Check pod status
kubectl describe pod -l app.kubernetes.io/instance=semaphore-chat

# Check events
kubectl get events --sort-by='.lastTimestamp'
```

### Database Connection Issues

```bash
# Verify PostgreSQL is running
kubectl get pods -l app.kubernetes.io/name=postgresql

# Check PostgreSQL logs
kubectl logs -l app.kubernetes.io/name=postgresql

# Test PostgreSQL connection from backend pod
kubectl exec -it deploy/semaphore-chat-backend -- sh -c 'psql "$DATABASE_URL"'
```

### Ingress Not Working

```bash
# Check ingress status
kubectl get ingress

# Check ingress controller logs
kubectl logs -n ingress-nginx -l app.kubernetes.io/component=controller
```

## Backup and Restore

### Backup PostgreSQL

```bash
# Create a backup job
kubectl run postgresql-backup --rm -i --tty --restart=Never \
  --image=bitnami/postgresql:16 \
  --env="PGPASSWORD=your-password" \
  -- pg_dump -h semaphore-chat-postgresql -U semaphore -d semaphore -Fc -f /backup.dump
```

### Restore PostgreSQL

```bash
# Restore from backup
kubectl run postgresql-restore --rm -i --tty --restart=Never \
  --image=bitnami/postgresql:16 \
  --env="PGPASSWORD=your-password" \
  -- pg_restore -h semaphore-chat-postgresql -U semaphore -d semaphore /backup.dump
```

## Security Best Practices

1. **Change Default Passwords**: Always set custom passwords for PostgreSQL, Redis, and JWT secrets
2. **Use TLS**: Enable TLS/HTTPS in production with cert-manager or manual certificates
3. **Limit Resource**: Configure resource limits to prevent resource exhaustion
4. **Network Policies**: Consider enabling network policies for pod-to-pod communication
5. **Regular Updates**: Keep images and dependencies updated
6. **External Secrets**: Use a secrets manager (Vault, External Secrets Operator) for production

## Support

- **Issues**: https://github.com/semaphore-chat/semaphore-chat/issues
- **Documentation**: https://github.com/semaphore-chat/semaphore-chat
- **Chart Version**: Check with `helm show chart oci://ghcr.io/semaphore-chat/semaphore-chat/charts/semaphore-chat`

## License

AGPL-3.0-only
