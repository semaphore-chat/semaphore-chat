# Passthrough replay proof

`proof.sh` runs passthrough replay recording end to end on one machine and checks the clip it makes.
It is not part of CI: it needs a few minutes, about 4 free CPU cores and the ports listed in the
script.

What it does:

1. Builds the production backend image (`backend/Dockerfile.prod`) and a small Python image (LiveKit SDK,
   numpy, ffmpeg).
2. Starts Redis, Postgres, LiveKit and LiveKit egress v1.8.4 with plain `docker run` on host networking
   (no Compose project, no Docker network), then the backend with `REPLAY_RECORDING=passthrough` and the
   replay worker (`node dist/src/worker.js`, same image), and seeds the e2e fixtures.
3. `pub.py` publishes a synthetic 3440x1440@30 VP8 simulcast screen share with share audio (DTX off,
   RED on, like the clients) as the seeded `admin` user. Every 5 s the picture flashes white while the
   audio beeps, from the same capture instant; a box moves 12 px per frame.
4. `drive.py` starts the replay buffer through the API, records for `RECORD_SECONDS` (default 100;
   `REPLAY_CHUNK_SECONDS` defaults to 20 here, so the clip spans several rollovers), takes a preview
   snapshot (and range-reads it), makes a `CLIP_SECONDS` (default 60) clip through
   `replay/capture-async`, and one through the synchronous `replay/capture`. Meanwhile it records a
   TrackComposite of the same tracks as the A/V ground truth.
5. Checks on the async clip, printed as JSON (`out/proof/result.txt`):
   - H.264 High + AAC-LC MP4 of the requested length;
   - A/V: the flash-to-beep offset in the clip against the TrackComposite's (within 40 ms, and
     spread by at most one frame across the clip);
   - audio joins: the publisher's audio is a continuous 440 Hz tone (plus noise) under the beeps; its phase,
     measured every 20 ms, must not jump within 0.5 s of an audio chunk join (no gap, repeat or click);
   - boundaries: every frame-to-frame step of the box is exactly one frame (no gap, no repeat) across
     the chunk splices.

Exit status 0 means every check passed. `KEEP=1` leaves the containers running; `out/` keeps the
recording, the snapshot and the clip.

Known limits of the check: the synthetic publisher drops or repeats a frame now and then, and under
load it can fall to about half its frame rate, which shows up as steps of 2 everywhere. The splice
check looks only at the frames within 200 ms of each splice, so a splice that coincides with a flash
or with a degraded stretch is judged on few frames.

`EGRESS_IMAGE=livekit/egress:<tag>` runs the proof on another egress version (default v1.14.1). The
chunk files are copied to `out/proof/chunks/` before the stop deletes them.

## Start rate

`startrate.sh <egress image> <n>` starts `n` video TrackEgresses on the synthetic share, every other
one right after the publisher (re)publishes, and counts the ones that never start writing (12 s
limit). Same host ports as `proof.sh`; don't run both at once.
