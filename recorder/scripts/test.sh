#!/usr/bin/env bash
# Runs the recorder's checks in Docker (no Go toolchain on the host): gofmt,
# go vet, golangci-lint, go test with a throwaway Redis (control tests),
# ffprobe (writer tests) and the image's minimal ffmpeg (AAC tests), so no
# test is skipped, a short fuzz run of the H.264 parser (FUZZTIME, 10s; 0
# skips it), and a build. CI runs this script too.
#
#   recorder/scripts/test.sh            # everything
#   recorder/scripts/test.sh -run Mux   # extra args go to go test
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
name="recorder-test-redis-$$"
lint_version=v2.15.0
fuzztime="${FUZZTIME:-10s}"

docker build -q --target test -t semaphore-recorder-test "$here" >/dev/null
# The tests share Redis's network namespace instead of a new network
docker run -d --rm --name "$name" redis:7-alpine >/dev/null
trap 'docker rm -f "$name" >/dev/null 2>&1 || true' EXIT

cache="${RECORDER_GO_CACHE:-$HOME/.cache/semaphore-recorder-go}"
mkdir -p "$cache"
docker run --rm --network "container:$name" \
  -u "$(id -u):$(id -g)" -e HOME=/tmp -e GOPATH=/cache/gopath -e GOCACHE=/cache/build \
  -e GOLANGCI_LINT_CACHE=/cache/lint -e CGO_ENABLED=0 \
  -e REDIS_ADDR=127.0.0.1:6379 -e REQUIRE_REDIS=1 -e REQUIRE_FFPROBE=1 \
  -v "$cache:/cache" -v "$here:/src" -w /src \
  semaphore-recorder-test sh -ec "
    test -z \"\$(gofmt -l .)\" || { gofmt -l .; echo 'gofmt: files above need formatting'; exit 1; }
    go vet ./...
    test -x /cache/gopath/bin/golangci-lint || GOBIN=/cache/gopath/bin go install github.com/golangci/golangci-lint/v2/cmd/golangci-lint@$lint_version
    /cache/gopath/bin/golangci-lint run ./...
    go test -count=1 $* ./...
    if [ \"$fuzztime\" != 0 ]; then
      go test -run '^\$' -fuzz '^FuzzParseSPS\$' -fuzztime $fuzztime ./internal/h264
      go test -run '^\$' -fuzz '^FuzzParse\$' -fuzztime $fuzztime ./internal/h264
    fi
    go build -buildvcs=false -o /dev/null ./cmd/recorder
  "
