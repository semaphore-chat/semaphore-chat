#!/usr/bin/env bash
# Regenerates the replay chunk fixtures the backend tests read, with the
# recorder's own writer, in the test image (scripts/test.sh builds it). The
# same image gives the same bytes.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
out="$here/../backend/test/fixtures/replay-chunks"
cache="${RECORDER_GO_CACHE:-$HOME/.cache/semaphore-recorder-go}"
mkdir -p "$out" "$cache"
docker build -q --target test -t semaphore-recorder-test "$here" >/dev/null
docker run --rm -u "$(id -u):$(id -g)" -e HOME=/tmp -e GOPATH=/cache/gopath -e GOCACHE=/cache/build \
  -e CGO_ENABLED=0 -e FIXTURES_DIR=/out -v "$cache:/cache" -v "$here:/src" -v "$out:/out" -w /src \
  semaphore-recorder-test go test -count=1 -run '^TestGenerateFixtures$' ./internal/webm
