# Passthrough replay proof

`proof.sh` runs passthrough replay recording end to end on one machine and checks the clip it makes.
It is not part of CI: it needs a few minutes, about 4 free CPU cores and the ports listed in the
script.

What it does:

1. Builds the production backend image (`backend/Dockerfile.prod`), the replay worker image (same
   file, target `replay-worker`), the replay recorder image (`recorder/`, target `production`) and a
   small Python image (LiveKit SDK, numpy, ffmpeg).
2. Starts Redis, Postgres, LiveKit and the recorder with plain `docker run` on host networking (no
   Compose project, no Docker network), then the backend with `REPLAY_RECORDING=passthrough` and the
   replay worker (read-only root, Redis and `REPLAY_*` only, as the Helm chart runs it), and seeds
   the e2e fixtures. `REPLAY_ENCODER` picks the worker's encoder (default `libx264`) and
   `WORKER_DOCKER_ARGS` gives it a GPU, e.g.
   `REPLAY_ENCODER=h264_nvenc WORKER_DOCKER_ARGS="--gpus all" scripts/replay-proof/proof.sh`, or
   `REPLAY_ENCODER=h264_qsv WORKER_DOCKER_ARGS="--device /dev/dri --group-add <render gid>"`.
3. `pub.py` publishes a synthetic 3440x1440@30 VP8 simulcast screen share with share audio (DTX off,
   RED on, like the clients) as the seeded `admin` user. Every 5 s the picture flashes white while the
   audio beeps, from the same capture instant; under the beeps runs a continuous 440 Hz tone; a box
   moves 12 px per frame.
4. `drive.py` starts the replay buffer through the API, records for `RECORD_SECONDS` (default 100;
   `REPLAY_CHUNK_SECONDS` defaults to 20 here, so the clip spans several chunk joins), takes a preview
   snapshot (and range-reads it), makes a 20 s clip through the synchronous `replay/capture`, then
   queues a `CLIP_SECONDS` (default 60) clip through `replay/capture-async` and stops the buffer right
   away, as ending a share does: the stop deletes the session's directory while the clip waits for
   the worker, and the clip must still be saved.
5. Checks on the async clip, printed as JSON (`out/proof/result.txt`):
   - H.264 High + AAC-LC MP4 of the requested length;
   - A/V flat: the flash-to-beep offsets across the clip spread by at most one frame (33 ms). The
     offset itself is printed for information (`median_offset_ms_info`): the recorder lines audio and
     video up by the publisher's RTCP sender reports, as viewers do, so it shows whatever offset the
     publisher's reports carry;
   - joins: every frame-to-frame step of the box within 200 ms of a chunk join is exactly one frame
     (no gap, no repeat). The joins come from the snapshot's ffconcat list;
   - audio at the joins: the tone's phase, measured every 20 ms, doesn't jump or dip within 0.5 s of a
     join;
   - a download of the last minute (`replay/stream`): H.264 + AAC-LC of about 60 s;
   - the preview decodes from start to end.

`CODEC=h264 scripts/replay-proof/proof.sh` publishes the share in H.264 instead and starts no replay
worker: the backend stream-copies the clips. The clip and the download must then have the chunks'
H.264 profile (whatever the publisher sent, not High), an edit list (`elst`) on both tracks, and the
preview must be an MP4; the backend log must have a `Copied clip ... no encode` line for the sync
clip, the async clip and the download, and no encode. The joins are checked on packets instead of
the box: an H.264 chunk starts on a keyframe, the Python publisher's encoder (OpenH264) makes its
keyframes at the flashes and then skips a frame or two, so every join falls on a flash and on such a
skip. Around each join the clip's video packets must be the previous chunk's last 0.28 s and the next
chunk's first 0.28 s, at the same times: none lost, none repeated. The chunk's start may sit a frame
or two off where the snapshot's list puts it (`chunk_start_offset_ms`): the copy's start is as
precise as that, on both tracks alike. The other checks are the same. `LK_PORT`,
`LK_TCP_PORT` and `RTC_PORTS=<first>-<last>` move LiveKit's ports when they are taken.

The recorder's counters (chunks, keyframe requests, dropped frames, lost packets) and its CPU and
memory while recording (median and peak of `docker stats`) are appended to `result.txt`.

Exit status 0 means every check passed. `KEEP=1` leaves the containers running; `out/` keeps the
recording, the snapshot, the clip and the chunk files (copied to `out/proof/chunks/` before the stop
deletes them). `out/` holds logs with local network addresses: don't commit it.

Known limits of the check: the synthetic publisher drops or repeats a frame now and then, and under
load it can fall to about half its frame rate, which shows up as steps of 2 everywhere. The join
check looks only at the frames within 200 ms of each join, so a join that coincides with a flash or
with a degraded stretch is judged on few frames.

## Encoder benchmark (no stack needed)

The replay worker image carries an encoder benchmark and a 15-second 3440x1440 screen-share sample
(scrolling text, a text pane, a playing video window, a moving pointer; VP8/Opus like the recorder
writes). It encodes the sample with the worker's own arguments and prints the encode time, size,
SSIM against the sample and the A/V start/duration differences, for one encoder or several quality
settings:

```bash
docker build -f backend/Dockerfile.prod --target replay-worker -t replay-worker .
docker run --rm --gpus all replay-worker node dist/src/encode-bench.js --encoder h264_nvenc --compare --quality 23,25,27
docker run --rm --device /dev/dri --group-add <render gid> replay-worker node dist/src/encode-bench.js --encoder h264_qsv --compare
```

`--compare` adds a libx264 run at the x264 settings. It exits 1, with the worker's start-up reason,
when the encoder can't run. On Kubernetes, run it as a one-off pod with the worker's GPU resources
(see the Helm chart's README).
