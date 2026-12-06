#!/usr/bin/env bash
#
# Checks a built replay worker image (backend/Dockerfile.prod, target
# replay-worker) without a GPU: FFmpeg has every clip encoder and the hardware
# paths, its libraries and the Intel drivers are all there, the GPL sources
# and the bundled npm packages' licenses ship, a clip encode works with
# libx264 on a read-only root, the hardware encoders fail at start with a
# clear reason when there is no GPU, and a worker takes a clip job through
# Redis and encodes it. Docker only; the Redis container shares its network
# namespace with the worker (no Docker network is created).
#
# Usage: scripts/replay-worker-image-check.sh <image>   (exit 0 = all passed)
#        REDIS_IMAGE=redis:7.4-alpine (default) for the job check
set -uo pipefail
# grep reads here-strings, not `echo | grep -q`: grep -q exits on the first match, echo dies of
# SIGPIPE, and pipefail turns a match into a failure (a flaky FAIL on a passing image).

IMAGE="${1:?usage: $0 <image>}"
PASS=0
FAILED=0
pass() { PASS=$((PASS + 1)); echo "ok   - $1"; }
fail() { FAILED=$((FAILED + 1)); echo "FAIL - $1"; [ -n "${2:-}" ] && echo "$2" | tail -15 | sed 's/^/       /'; }
in_image() { docker run --rm --entrypoint "" "$IMAGE" "$@" 2>&1; }
expect() { # expect <name> <regex> <output>
  if grep -Eq -- "$2" <<<"$3"; then pass "$1"; else fail "$1 (wanted /$2/)" "$3"; fi
}

out=$(in_image ffmpeg -hide_banner -version)
expect "ffmpeg runs" '^ffmpeg version [0-9]' "$out"
expect "GPL build, no nonfree" '--enable-gpl' "$out"
if grep -q -- '--enable-nonfree' <<<"$out"; then fail "no --enable-nonfree" "$out"; else pass "no --enable-nonfree"; fi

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
if grep -q 'not found' <<<"$out"; then fail "all libraries resolve" "$out"; else pass "all libraries resolve"; fi
out=$(in_image sh -c 'ls /usr/lib/x86_64-linux-gnu/dri/ /usr/lib/x86_64-linux-gnu/ | grep -E "iHD_drv_video|libmfx-gen.so.1.2|libvpl.so.2"')
for f in iHD_drv_video.so libmfx-gen.so.1.2 libvpl.so.2; do expect "has $f" "$f" "$out"; done
out=$(in_image sh -c 'ls /usr/share/doc/ffmpeg/source/')
expect "ships the FFmpeg source" 'ffmpeg-[0-9.]+\.tar\.xz$' "$out"
expect "ships the FFmpeg signature" 'ffmpeg-[0-9.]+\.tar\.xz\.asc' "$out"
expect "ships the FFmpeg licenses" 'COPYING.GPLv2' "$out"
# x264's Debian source package, the version of the installed libx264
out=$(in_image sh -c 'v=$(dpkg-query -W -f="\${source:Version}" libx264-164); echo "installed ${v#*:}"; ls /usr/share/doc/ffmpeg/source/x264/')
want=$(echo "$out" | sed -n 's/^installed //p')
expect "ships the x264 source (.dsc)" "^x264_${want//+/\\+}\.dsc$" "$out"
expect "ships the x264 source (orig tarball)" '^x264_.*\.orig\.tar\.' "$out"
L=/usr/share/licenses/semaphore-replay-worker
out=$(in_image sh -c "head -2 $L/THIRD_PARTY_LICENSES.txt; grep -cE '^={72}\$' $L/THIRD_PARTY_LICENSES.txt; grep -E '^(rxjs|bullmq|ioredis|@nestjs/core) ' $L/THIRD_PARTY_LICENSES.txt; grep -c 'ships no license text' $L/THIRD_PARTY_LICENSES.txt; ls $L")
expect "bundled npm licenses: file" 'Third-party npm packages bundled into the replay worker' "$out"
for pkg in rxjs bullmq ioredis @nestjs/core; do expect "bundled npm licenses: $pkg" "^$pkg [0-9]" "$out"; done
count=$(echo "$out" | sed -n 3p)
if [ "${count:-0}" -ge 30 ]; then pass "bundled npm licenses: $count packages"; else fail "bundled npm licenses: at least 30 packages" "$out"; fi
expect "bundled npm licenses: every package has its text" '^0$' "$(echo "$out" | grep -E '^[0-9]+$' | tail -1)"
expect "bundled legal comments" 'worker\.js\.LEGAL\.txt' "$out"
out=$(in_image sh -c 'id -u; ls /app/backend/dist/src/; ls /app/replay-bench/; ls /app/node_modules 2>&1 | head -1; for c in npm npx yarn yarnpkg corepack; do command -v $c; done; echo pm-done')
expect "runs as uid 1001" '^1001$' "$out"
expect "worker bundle" 'worker\.js' "$out"
expect "queue check bundle" 'queue-check\.js' "$out"
expect "bench sample" 'sample\.webm' "$out"
expect "no node_modules" 'No such file' "$out"
pm=$(echo "$out" | grep -E '/(npm|npx|yarn|yarnpkg|corepack)$')
if [ -z "$pm" ]; then pass "no package managers"; else fail "no package managers" "$pm"; fi

# The worker's own refusal: exit 1 after its error line (not docker's 125/126/127)
worker_exits() { # worker_exits <name> <code> <output>
  if [ "$2" -eq 1 ] && echo "$3" | sed 's/\x1b\[[0-9;]*m//g' | grep -q 'ERROR \[ReplayWorker\] REPLAY_ENCODER='; then
    pass "$1: worker exits 1 with its error"
  else
    fail "$1: worker exits 1 with its error (exit $2)" "$3"
  fi
}

RO=(--read-only --tmpfs /tmp:rw,uid=1001,gid=1001 --cap-drop ALL --security-opt no-new-privileges)
out=$(docker run --rm "${RO[@]}" "$IMAGE" node dist/src/encode-bench.js --encoder libx264 2>&1); code=$?
if [ $code -eq 0 ]; then pass "libx264 clip encode (read-only root)"; else fail "libx264 clip encode (exit $code)" "$out"; fi
echo "$out" | sed 's/^/       /'
expect "bench reports SSIM" 'ssim=0\.9[0-9]+' "$out"
expect "bench A/V start aligned" 'av_start_diff_ms=-?[0-9]{1,2} ' "$out"

out=$(docker run --rm "${RO[@]}" -e REPLAY_ENCODER=h264_nvenc "$IMAGE" 2>&1); code=$?
worker_exits "NVENC without a GPU" "$code" "$out"
expect "NVENC without a GPU: says why" 'REPLAY_ENCODER=h264_nvenc: a test encode failed: .*(libcuda|CUDA|nvenc)' "$out"
out=$(docker run --rm "${RO[@]}" -e REPLAY_ENCODER=h264_qsv "$IMAGE" 2>&1); code=$?
worker_exits "QSV without a GPU" "$code" "$out"
expect "QSV without a GPU: says why" 'no Intel render node in /dev/dri' "$out"
out=$(docker run --rm "${RO[@]}" -e REPLAY_ENCODER=h264_vaapi -e REPLAY_ENCODER_DEVICE=/dev/dri/renderD128 "$IMAGE" 2>&1); code=$?
worker_exits "VAAPI without a GPU" "$code" "$out"
expect "VAAPI without a GPU: says why" 'test encode on /dev/dri/renderD128 failed' "$out"
# A libx264 worker on a real Redis takes one clip job (queued by the bundled
# queue check, like the API queues them) and encodes it
REDIS="replay-worker-check-redis-$$"
NAME="replay-worker-check-$$"
cleanup() { docker rm -f "$NAME" "$REDIS" >/dev/null 2>&1; }
trap cleanup EXIT
NET=(--network "container:$REDIS")
docker run -d --name "$REDIS" "${REDIS_IMAGE:-redis:7.4-alpine}" >/dev/null
for _ in $(seq 1 30); do
  docker exec "$REDIS" redis-cli ping 2>/dev/null | grep -q PONG && break
  sleep 1
done
docker run -d --name "$NAME" "${NET[@]}" "${RO[@]}" -e REDIS_HOST=127.0.0.1 -e REDIS_PORT=6379 "$IMAGE" >/dev/null
for _ in $(seq 1 60); do
  docker logs "$NAME" 2>&1 | grep -qE 'Replay worker encoding clips|ERROR' && break
  [ "$(docker inspect -f '{{.State.Running}}' "$NAME")" = true ] || break
  sleep 1
done
out=$(docker logs "$NAME" 2>&1 | grep -E 'Replay worker encoding clips|ERROR' | head -3)
expect "libx264: worker starts" 'Replay worker encoding clips with libx264 \(preset faster, crf 18\), ffmpeg [0-9]' "$out"
out=$(docker run --rm "${NET[@]}" "${RO[@]}" -e REDIS_HOST=127.0.0.1 -e REDIS_PORT=6379 "$IMAGE" \
  node dist/src/queue-check.js --seconds 10 --timeout 180 2>&1); code=$?
echo "$out" | sed 's/^/       /'
if [ $code -eq 0 ]; then pass "clip job through Redis: finished"; else fail "clip job through Redis: finished (exit $code)" "$out"; fi
expect "clip job through Redis: libx264, no fallback" '"encoder":"libx264","fallback":false' "$out"
clip=$(echo "$out" | sed -n 's/.*"outputPath":"\([^"]*\)".*/\1/p')
out=$(docker exec "$NAME" ffprobe -v error -show_entries stream=codec_name,profile:format=duration -of csv=p=0 "${clip:-/missing}" 2>&1)
expect "clip job through Redis: H.264 High video" '^h264,High' "$out"
expect "clip job through Redis: AAC-LC audio" '^aac,LC' "$out"
expect "clip job through Redis: 10 s" '^10\.0' "$out"
out=$(docker logs "$NAME" 2>&1)
expect "clip job through Redis: the worker logs it" 'Encoded clip .* \(10\.0s, 3440x1440, libx264\)' "$out"
cleanup

echo
echo "$PASS passed, $FAILED failed"
[ "$FAILED" -eq 0 ]
