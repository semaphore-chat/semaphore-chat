# Release Process

Semaphore Chat uses a tag-based release workflow with support for full releases, component hotfixes, and manual builds.

## Tag Patterns

| Tag Pattern | What it Triggers |
|-------------|------------------|
| `v*.*.*` | Full release: Docker + Helm + native apps + GitHub Release |
| `docker-v*.*.*` | Docker images to GHCR only |
| `helm-v*.*.*` | Helm chart to GHCR only |

## Creating a Release

### Pre-release checks

The Docker publish workflow gates image publishing on a Trivy scan against the **live** advisory database, so a release can fail on advisories published after the last green PR run. Scan and patch dependencies *before* tagging:

```bash
# Scan the lockfile against current advisories (same severity gate as CI)
docker run --rm -v "$PWD:/repo" aquasec/trivy fs \
  --severity HIGH,CRITICAL --ignore-unfixed \
  --ignorefile /repo/.trivyignore --scanners vuln /repo/pnpm-lock.yaml
```

If it reports findings, bump the affected packages to their fixed versions — for transitive dependencies, add a `pnpm.overrides` entry in the root `package.json` and regenerate the lockfile:

```bash
docker compose run --rm -v "$PWD:/workspace" backend \
  sh -c 'cd /workspace && pnpm install --lockfile-only'
```

Then rebuild images (`docker compose build`), re-run the test suites, and re-scan before proceeding. This keeps the release atomic — otherwise a failed image publish requires a `docker-v*` hotfix tag from a later commit, and the `latest` tag must be repointed manually (component tags don't apply it).

Also confirm that every pnpm patch (root `package.json`, `pnpm.patchedDependencies`) still applies:

```bash
# fails with ERR_PNPM_UNUSED_PATCH / ERR_PNPM_PATCH_FAILED if a patch no longer matches
docker compose run --rm -v "$PWD:/workspace" backend \
  sh -c 'cd /workspace && pnpm install --lockfile-only'
```

### Full Release

```bash
git checkout main
git pull origin main

# Update CHANGELOG.md, commit
git add CHANGELOG.md
git commit -m "docs: update changelog for v1.0.0"

# Tag and push
git tag v1.0.0
git push origin main
git push origin v1.0.0
```

This triggers:

- Docker images published to GHCR (backend, frontend, recorder)
- Helm chart published to GHCR
- Native apps built for Windows, Linux and Android
- One GitHub Release with the native apps, their update manifest and `SHA256SUMS`, after which the native update feed moves

A pre-release tag (`v1.0.0-rc.1`) publishes images and the chart, but no GitHub release.

### Component Hotfixes

```bash
# Docker images only
git tag docker-v1.0.1 && git push origin docker-v1.0.1

# Helm chart only
git tag helm-v1.0.1 && git push origin helm-v1.0.1
```

### Manual Build

Go to GitHub Actions, select the workflow, click "Run workflow" and specify a version. For the Release workflow this is a dry run: it publishes nothing.

## Release Artifacts

### GitHub Release

| Artifact | Description |
|----------|-------------|
| `Semaphore-Chat-Native-Setup-X.X.X-x64.exe`, `semaphore-chat-native-X.X.X-windows-x86_64.zip` | Windows installer and portable zip |
| `Semaphore-Chat-Native-X.X.X-x86_64.AppImage` | Linux, any distribution |
| `semaphore-chat-native_X.X.X_amd64.deb` | Debian/Ubuntu package |
| `semaphore-chat-native-X.X.X-1.x86_64.rpm` | Fedora/openSUSE package |
| `semaphore-chat-native-X.X.X-android-arm64.apk` | Android app |
| `Semaphore-Chat-Windows.exe`, `-Linux.AppImage`, `-Linux.deb`, `-Linux.rpm`, `-Android.apk` | The same files under names without a version, for stable download links |
| `native-latest.json`, `native-latest.json.sig` | Signed update manifest |
| `SHA256SUMS` | Checksums of every file |

### Docker Images (GHCR)

```
ghcr.io/semaphore-chat/semaphore-chat-backend:1.0.0
ghcr.io/semaphore-chat/semaphore-chat-frontend:1.0.0
```

Tags: `1.0.0`, `1.0`, `1`, `latest`, `sha-<short>`

### Helm Chart (GHCR OCI)

```bash
helm install semaphore-chat oci://ghcr.io/semaphore-chat/semaphore-chat/charts/semaphore-chat --version 1.0.0
```

## Auto-Update

The native apps read a signed manifest from the `native-preview-feed` release, which the release workflow moves once the new release is published. See `native/docs/packaging.md` in the repository.

The old Electron app (last built for 0.16.0) looks for `latest.yml` in the latest release. Releases no longer carry it, so it never finds an update.

## Version Management

Versions are injected from git tags during CI -- no need to manually update `package.json` or `Chart.yaml`.

Follow [Semantic Versioning](https://semver.org/): MAJOR (breaking), MINOR (features), PATCH (fixes).

## Troubleshooting

| Issue | Solution |
|-------|----------|
| Auto-update not working | Check that the `native-preview-feed` release serves the new version |
| Build failures | Check Actions logs, verify Node.js v20 compat |
| Version mismatch | Verify tag format matches expected patterns |
