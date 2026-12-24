# Release Process

Semaphore Chat releases from `vX.Y.Z` tags: full releases, and patch releases of only the server or only the apps.

## Tag Patterns

| Tag Pattern | What it Triggers |
|-------------|------------------|
| `v*.*.*` | A release: Docker + Helm + native apps + GitHub Release, or the parts its changelog section lists (see [Releasing only some parts](#releasing-only-some-parts)) |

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

Then rebuild images (`docker compose build`), re-run the test suites, and re-scan before proceeding. This keeps the release atomic: release tags can't be moved or deleted, so a failed image publish costs the next version number.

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

Tags are plain `vX.Y.Z`: the workflows refuse a pre-release tag (`v1.0.0-rc.1`) and publish nothing.

### Releasing only some parts

A version's `CHANGELOG.md` section may list what it ships:

```markdown
## [1.0.1] - 2026-12-28

Parts: Server

### Fixed
- ...
```

| Line | Publishes |
|------|-----------|
| none, or `Parts: Server, Desktop, Android` | Everything |
| `Parts: Server` | Images and chart, and a GitHub release titled `Server X.Y.Z` with notes only. It isn't "Latest" and the apps' update feed doesn't move |
| `Parts: Desktop, Android` | The native apps, with their release and update feed. No images, no chart |
| `Parts: Android` | The Android app. The release also carries the previous desktop downloads under their fixed names, and the desktop app is offered nothing |
| `Parts: Desktop` | The desktop apps, in a release titled `Desktop X.Y.Z`. It carries the previous APK under its fixed name, and the Android app is offered nothing |

A release that leaves a part out is required to:

- be a patch release (`X.Y.0` always ships everything);
- be newer than every other `v*` tag;
- leave out only parts with no changed files since the release that last published them.

The workflows ask GitHub and ghcr.io what each earlier tag published. A tag whose run failed, or is still building, doesn't count for what it didn't publish, so let the previous release's runs finish before you tag a partial one. If GitHub or ghcr.io can't answer, the run stops: re-run it.

A full release is required when both the server and the apps changed, for every minor or major version, and for a fix to an older line. A version number is used once: after a server-only `1.0.1` there are no `1.0.1` apps.

The workflows refuse an unknown word, an empty or repeated line, a near miss such as `Part:`, or a version heading that isn't `## [X.Y.Z]`, before publishing anything. A dry run of the Release workflow shows the refusal before the tag.

For a hotfix, merge the fix to `main` first, then branch from the newest tag:

```bash
git fetch origin --tags
git switch -c hotfix/1.0.1 v1.0.0
git cherry-pick <fix commit>
# add the CHANGELOG section with its Parts line, commit, push the branch
gh workflow run release.yml --ref hotfix/1.0.1 -f version=1.0.1   # dry run
# ships the server: build and scan the images; without a version it pushes only branch and sha- tags
gh workflow run docker-publish.yml --ref hotfix/1.0.1
git tag -a v1.0.1 -m "v1.0.1" && git push origin v1.0.1
```

Afterwards copy the changelog section to `main`. The next full release has no `Parts:` line.

If a tag's run fails for a code reason, use the next number, and list in it every part that isn't published yet (or ship everything).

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

The old Electron app (last built for 0.16.1) looks for `latest.yml` in the latest release. Releases no longer carry it, so it never finds an update.

## Version Management

Versions are injected from git tags during CI -- no need to manually update `package.json` or `Chart.yaml`.

Follow [Semantic Versioning](https://semver.org/): MAJOR (breaking), MINOR (features), PATCH (fixes).

## Troubleshooting

| Issue | Solution |
|-------|----------|
| Auto-update not working | Check that the `native-preview-feed` release serves the new version |
| Build failures | Check Actions logs, verify Node.js v20 compat |
| Version mismatch | Verify tag format matches expected patterns |
