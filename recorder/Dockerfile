# Replay recorder: records screen shares for passthrough replay (see README.md).
# Build from the recorder/ directory: docker build -t semaphore-recorder recorder

# ============================================
# The AAC encoder (H.264 shares' audio, internal/aac): a static FFmpeg with
# only the Ogg demuxer, the Opus decoder, the native AAC encoder and the
# ADTS muxer. LGPL (no --enable-gpl, no external libraries), from the
# release tarball, checked by sha256 and by its signature against FFmpeg's
# release signing key (docker/ffmpeg-release-key.asc, pinned by
# fingerprint). Same release as backend/Dockerfile.prod. The image carries
# the source tarball and the licence next to the binary.
# ============================================
FROM alpine:3.22 AS ffmpeg
ARG FFMPEG_VERSION=8.1.4
ARG FFMPEG_SHA256=8155bdaf6640bfcec206d543a152832d1737a225eb64edf7d9e4f912f0f04bac
ARG FFMPEG_KEY_FINGERPRINT=FCF986EA15E6E293A5644F10B4322F04D67658D8
COPY docker/ffmpeg-release-key.asc /tmp/ffmpeg-release-key.asc
RUN set -eux; \
    apk add --no-cache build-base nasm curl gnupg gpgv xz; \
    export GNUPGHOME="$(mktemp -d)"; \
    fpr="$(gpg --show-keys --with-colons /tmp/ffmpeg-release-key.asc | awk -F: '$1 == "fpr" { print $10; exit }')"; \
    test "$fpr" = "$FFMPEG_KEY_FINGERPRINT"; \
    gpg --dearmor < /tmp/ffmpeg-release-key.asc > /tmp/ffmpeg-release-key.gpg; \
    mkdir /src; cd /src; \
    curl -fsSL -o ffmpeg.tar.xz "https://ffmpeg.org/releases/ffmpeg-${FFMPEG_VERSION}.tar.xz"; \
    curl -fsSL -o ffmpeg.tar.xz.asc "https://ffmpeg.org/releases/ffmpeg-${FFMPEG_VERSION}.tar.xz.asc"; \
    echo "${FFMPEG_SHA256}  ffmpeg.tar.xz" | sha256sum -c -; \
    gpgv --keyring /tmp/ffmpeg-release-key.gpg ffmpeg.tar.xz.asc ffmpeg.tar.xz; \
    mkdir ffmpeg; tar -xJf ffmpeg.tar.xz -C ffmpeg --strip-components=1; \
    cd ffmpeg; \
    ./configure \
      --prefix=/opt/ffmpeg \
      --pkg-config-flags=--static --extra-ldflags=-static --enable-static --disable-shared \
      --disable-autodetect --disable-everything \
      --disable-debug --disable-doc --disable-network \
      --disable-ffplay --disable-ffprobe --disable-avdevice --disable-swscale \
      --enable-protocol=pipe \
      --enable-demuxer=ogg --enable-parser=opus --enable-decoder=opus \
      --enable-encoder=aac --enable-muxer=adts \
      --enable-swresample --enable-filter=aformat,anull,aresample,abuffer,abuffersink; \
    make -j"$(nproc)"; \
    mkdir -p /out/licenses/ffmpeg; \
    strip -o /out/ffmpeg ffmpeg; \
    /out/ffmpeg -hide_banner -version; \
    /out/ffmpeg -hide_banner -encoders | grep -q ' aac '; \
    cp /src/ffmpeg.tar.xz "/out/licenses/ffmpeg/ffmpeg-${FFMPEG_VERSION}.tar.xz"; \
    cp /src/ffmpeg.tar.xz.asc "/out/licenses/ffmpeg/ffmpeg-${FFMPEG_VERSION}.tar.xz.asc"; \
    cp COPYING.LGPLv2.1 LICENSE.md /out/licenses/ffmpeg/; \
    sed -n 's/^FFMPEG_CONFIGURATION=//p' ffbuild/config.mak > /out/licenses/ffmpeg/CONFIGURE.txt

# ============================================
# Tests (scripts/test.sh, CI): Go, ffmpeg/ffprobe for the writer and AAC
# tests, and the image's own minimal ffmpeg, the encoder the AAC tests run
# ============================================
FROM golang:1.26 AS test
RUN apt-get update -y && apt-get install -y --no-install-recommends ffmpeg && rm -rf /var/lib/apt/lists/*
COPY --from=ffmpeg /out/ffmpeg /usr/local/bin/ffmpeg-aac
ENV RECORDER_TEST_AAC_FFMPEG=/usr/local/bin/ffmpeg-aac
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
COPY --from=ffmpeg /out/ffmpeg /ffmpeg
COPY --from=ffmpeg /out/licenses /licenses
EXPOSE 8090
USER nonroot:nonroot
ENTRYPOINT ["/recorder"]
