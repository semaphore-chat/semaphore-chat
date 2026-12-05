# Replay recorder: records screen shares for passthrough replay (see README.md).
# Build from the recorder/ directory: docker build -t semaphore-recorder recorder

# ============================================
# Tests (scripts/test.sh, CI): Go plus ffprobe for the WebM writer test
# ============================================
FROM golang:1.26 AS test
RUN apt-get update -y && apt-get install -y --no-install-recommends ffmpeg && rm -rf /var/lib/apt/lists/*
WORKDIR /src

# ============================================
# Build
# ============================================
FROM golang:1.26 AS build
WORKDIR /src
COPY go.mod go.sum ./
RUN go mod download
COPY . .
ARG VERSION=dev
RUN CGO_ENABLED=0 go build -trimpath -ldflags "-s -w -X main.version=${VERSION}" -o /out/recorder ./cmd/recorder

# ============================================
# Runtime: a static binary, no shell
# ============================================
FROM gcr.io/distroless/static-debian12:nonroot AS production
ARG GITHUB_REPOSITORY
ARG BUILD_DATE
LABEL org.opencontainers.image.title="semaphore-chat-recorder" \
      org.opencontainers.image.description="Records screen shares for passthrough replay" \
      org.opencontainers.image.source="https://github.com/${GITHUB_REPOSITORY}" \
      org.opencontainers.image.created="${BUILD_DATE}"
COPY --from=build /out/recorder /recorder
EXPOSE 8090
USER nonroot:nonroot
ENTRYPOINT ["/recorder"]
