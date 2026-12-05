#!/usr/bin/env bash
#
# Checks a built replay worker image (backend/Dockerfile.prod, target
# replay-worker) without a GPU: FFmpeg has every clip encoder and the hardware
# paths, its libraries and the Intel/AMD drivers are all there, a real clip
# encode works with libx264 on a read-only root, and the hardware encoders
# fail at start with a clear reason when there is no GPU.
#
# Usage: scripts/replay-worker-image-check.sh <image>   (exit 0 = all passed)
set -uo pipefail

IMAGE="${1:?usage: $0 <image>}"
PASS=0
FAILED=0
pass() { PASS=$((PASS + 1)); echo "ok   - $1"; }
fail() { FAILED=$((FAILED + 1)); echo "FAIL - $1"; [ -n "${2:-}" ] && echo "$2" | tail -15 | sed 's/^/       /'; }
in_image() { docker run --rm --entrypoint "" "$IMAGE" "$@" 2>&1; }
expect() { # expect <name> <regex> <output>
  if echo "$3" | grep -Eq -- "$2"; then pass "$1"; else fail "$1 (wanted /$2/)" "$3"; fi
}

out=$(in_image ffmpeg -hide_banner -version)
expect "ffmpeg runs" '^ffmpeg version [0-9]' "$out"
expect "GPL build, no nonfree" '--enable-gpl' "$out"
if echo "$out" | grep -q -- '--enable-nonfree'; then fail "no --enable-nonfree" "$out"; else pass "no --enable-nonfree"; fi

out=$(in_image ffmpeg -hide_banner -encoders)
for enc in libx264 h264_nvenc h264_qsv h264_vaapi aac; do
  expect "encoder $enc" " $enc " "$out"
done
out=$(in_image ffmpeg -hide_banner -hwaccels)
for hw in cuda vaapi qsv; do expect "hwaccel $hw" "^$hw\$" "$out"; done
out=$(in_image ffmpeg -hide_banner -filters)
for f in scale pad format hwupload aresample ssim; do expect "filter $f" " $f " "$out"; done
out=$(in_image ffmpeg -hide_banner -demuxers)
for d in concat matroska,webm lavfi; do expect "demuxer $d" " $d " "$out"; done

out=$(in_image sh -c 'ldd /usr/local/bin/ffmpeg /usr/local/bin/ffprobe')
if echo "$out" | grep -q 'not found'; then fail "all libraries resolve" "$out"; else pass "all libraries resolve"; fi
out=$(in_image sh -c 'ls /usr/lib/x86_64-linux-gnu/dri/ /usr/lib/x86_64-linux-gnu/ | grep -E "iHD_drv_video|libmfx-gen.so.1.2|libvpl.so.2"')
for f in iHD_drv_video.so libmfx-gen.so.1.2 libvpl.so.2; do expect "has $f" "$f" "$out"; done
out=$(in_image sh -c 'ls /usr/share/doc/ffmpeg/source/')
expect "ships the FFmpeg source" 'ffmpeg-[0-9.]+\.tar\.xz' "$out"
expect "ships the FFmpeg licenses" 'COPYING.GPLv2' "$out"
out=$(in_image sh -c 'id -u; ls /app/backend/dist/src/; ls /app/replay-bench/; ls /app/node_modules 2>&1 | head -1')
expect "runs as uid 1001" '^1001$' "$out"
expect "worker bundle" 'worker\.js' "$out"
expect "bench sample" 'sample\.webm' "$out"
expect "no node_modules" 'No such file' "$out"

RO=(--read-only --tmpfs /tmp:rw,uid=1001,gid=1001 --cap-drop ALL --security-opt no-new-privileges)
out=$(docker run --rm "${RO[@]}" "$IMAGE" node dist/src/encode-bench.js --encoder libx264 2>&1); code=$?
if [ $code -eq 0 ]; then pass "libx264 clip encode (read-only root)"; else fail "libx264 clip encode (exit $code)" "$out"; fi
echo "$out" | sed 's/^/       /'
expect "bench reports SSIM" 'ssim=0\.9[0-9]+' "$out"
expect "bench A/V start aligned" 'av_start_diff_ms=-?[0-9]{1,2} ' "$out"

out=$(docker run --rm "${RO[@]}" -e REPLAY_ENCODER=h264_nvenc "$IMAGE" 2>&1); code=$?
if [ $code -ne 0 ]; then pass "NVENC without a GPU: worker exits"; else fail "NVENC without a GPU: worker exits" "$out"; fi
expect "NVENC without a GPU: says why" 'REPLAY_ENCODER=h264_nvenc: a test encode failed: .*(libcuda|CUDA|nvenc)' "$out"
out=$(docker run --rm "${RO[@]}" -e REPLAY_ENCODER=h264_qsv "$IMAGE" 2>&1); code=$?
if [ $code -ne 0 ]; then pass "QSV without a GPU: worker exits"; else fail "QSV without a GPU: worker exits" "$out"; fi
expect "QSV without a GPU: says why" 'no Intel render node in /dev/dri' "$out"
out=$(docker run --rm "${RO[@]}" -e REPLAY_ENCODER=h264_vaapi -e REPLAY_ENCODER_DEVICE=/dev/dri/renderD128 "$IMAGE" 2>&1); code=$?
if [ $code -ne 0 ]; then pass "VAAPI without a GPU: worker exits"; else fail "VAAPI without a GPU: worker exits" "$out"; fi
expect "VAAPI without a GPU: says why" 'test encode on /dev/dri/renderD128 failed' "$out"
# libx264 passes the check and starts (no Redis here: stopped after the log line)
NAME="replay-worker-check-$$"
docker run -d --name "$NAME" "${RO[@]}" -e REDIS_HOST=127.0.0.1 -e REDIS_PORT=1 "$IMAGE" >/dev/null
for _ in $(seq 1 60); do
  docker logs "$NAME" 2>&1 | grep -qE 'Replay worker encoding clips|ERROR' && break
  [ "$(docker inspect -f '{{.State.Running}}' "$NAME")" = true ] || break
  sleep 1
done
out=$(docker logs "$NAME" 2>&1 | grep -E 'Replay worker encoding clips|ERROR' | head -3)
docker rm -f "$NAME" >/dev/null
expect "libx264: worker starts" 'Replay worker encoding clips with libx264 \(preset faster, crf 18\), ffmpeg [0-9]' "$out"

echo
echo "$PASS passed, $FAILED failed"
[ "$FAILED" -eq 0 ]
