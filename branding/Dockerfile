# Pinned image for scripts/brand-assets.sh: renders every icon in the repository from branding/.
#
# The base tag and the package archive date are the ones native/docker/Dockerfile.build uses, so
# librsvg, cairo, pixman, zlib and Pillow are fixed versions and a run produces the same bytes
# anywhere. That is what lets CI (`scripts/brand-assets.sh --check`) compare the committed assets
# with a fresh render. Moving the date is a deliberate change: rerun the script and commit.
FROM archlinux:base-devel-20261101.0.620205

RUN echo 'Server = https://archive.archlinux.org/repos/2026/11/01/$repo/os/$arch' > /etc/pacman.d/mirrorlist \
 && for attempt in 1 2 3 4; do \
      pacman -Syyuu --noconfirm \
      && pacman -S --noconfirm --needed librsvg python python-pillow \
      && break; \
      if [ "$attempt" = 4 ]; then echo "pacman failed 4 times" >&2; exit 1; fi; \
      echo "pacman attempt $attempt failed; retrying" >&2; \
      sleep $((attempt * 20)); \
    done \
 && rm -rf /var/cache/pacman/pkg/*

WORKDIR /work
