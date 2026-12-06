# Proposed CLAUDE.md change: native ships in the vX.Y.Z release

Not applied: changes to the repository `CLAUDE.md` need the owner's approval. From 0.12.0 on, a
`vX.Y.Z` tag ships the native clients next to Electron (`.github/workflows/release.yml`), so
"Cutting a release" changes in steps 5 and 6. To apply, replace those two steps with the text
below. (The earlier proposal, a separate "Cutting a native preview release" section for
`native-vX.Y.Z` tags, is withdrawn: that path is retired after 0.12.0.)

---

**5. What the tag publishes:**

| Workflow | Publishes |
|---|---|
| `docker-publish.yml` | `ghcr.io/semaphore-chat/semaphore-chat-backend` and `-frontend` (and `-replay-worker`, `-recorder`), tagged `X.Y.Z`, `X.Y` and `X`. The Trivy scan blocks on HIGH/CRITICAL: fix new CVEs (apk floors in the Dockerfiles, `pnpm.overrides`) before tagging |
| `release.yml` | The GitHub Release `vX.Y.Z`, titled `Semaphore Chat X.Y.Z`: the Electron Windows installer and Linux AppImage, .deb and .rpm (with `latest.yml`, `latest-linux.yml`), the native Linux packages, Windows zip and installer and signed Android APK, `native-latest.json` and its `.sig`, and one `SHA256SUMS`. Body: the CHANGELOG section, downloads, and "Native clients (preview)". Created as a draft, published as Latest once every file is up, then the native update feed (`native-preview-feed`) moves. A native build failure fails the release. `latest.json` is signed with the `NATIVE_UPDATE_SIGNING_KEY` secret (Ed25519); never print it |
| `helm-publish.yml` | The Helm chart, version `X.Y.Z`, to GHCR |

Tags are plain `vX.Y.Z`: a pre-release tag (`vX.Y.Z-rc.1`) would publish images and the chart
but no GitHub release, because `release.yml` refuses it. If a release run fails, re-run the failed
jobs (`publish` and `feed` are re-runnable); never delete a published release
(`native/docs/packaging.md`, "If a release run fails").
Single-artifact re-releases use `docker-vX.Y.Z`, `electron-vX.Y.Z` or `helm-vX.Y.Z` tags. Before
tagging, dry-run the GitHub release: `gh workflow run release.yml -f version=X.Y.Z`, then check the
`release-X.Y.Z` artifact (no secret, no tag, no release). Native details:
`native/docs/packaging.md`, "Releasing".

**6. Verify.** Watch the three runs (`gh run list --event push --limit 5`, `gh run watch <id> --exit-status`), check `gh release view vX.Y.Z` lists every artifact (Electron's and native's), that `curl -sL https://github.com/semaphore-chat/semaphore-chat/releases/download/native-preview-feed/latest.json` shows `X.Y.Z`, and that `docker manifest inspect ghcr.io/semaphore-chat/semaphore-chat-backend:X.Y.Z` resolves. The body already carries the changelog section when `CHANGELOG.md` has one for the version; if you edit it, keep the "Native clients (preview)" section.
