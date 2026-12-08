# Replay buffer without a live transcode: spike results

> **Outcome.** Passthrough recording no longer uses TrackEgress: the joins between separate egress files
> couldn't be made exact for both audio and video, so it records with the dedicated replay recorder
> (`recorder/`, see its README). LiveKit Egress is no longer part of replay in any mode: the recorder is
> the only recording path, it records H.264 only, and clips are stream-copied from its chunks. This page
> keeps the measurements that led there; the Egress figures below are history.

Question: can the replay buffer record each screen share as the publisher encoded it (LiveKit TrackEgress,
no transcode), roll it into chunks, and do all encoding at clip time? Or does it need its own recorder
service? Measured locally against `livekit/egress:v1.8.4` and `livekit/livekit-server:v1.13.7`. The
publisher and the A/V and boundary analysis are reused by the end-to-end check in `scripts/replay-proof/`.

**Setup.** A synthetic publisher (`pub.py`, LiveKit Python SDK, libwebrtc encoder, so it answers PLIs like a
real client) sends a 3440x1440@30 VP8 simulcast screen share with the clients' settings (top layer bitrate
from `screen_share_bitrate`, Balanced degradation) and a screen-share audio track with DTX off and RED on, as
both clients publish it. Every 5 s it shows white frames and starts a 1 kHz beep at the same capture instant.
The content is easy (blocky "text", a moving window, a scrolling band: about 2.5 Mbps), so CPU numbers for
encoding are a lower bound for real content.

## 1. A/V offset of separate video (.webm) and audio (.ogg) TrackEgress, muxed by startedAt

Eight trials, each starting a fresh video and audio TrackEgress at random spacing (0-1.5 s, either order),
recording 12 s (2-3 flash/beep pairs). Ground truth per trial: a TrackComposite of the same two tracks running
at the same time, which syncs them in one pipeline from RTCP sender reports. (Truth matters: the test
publisher's own audio latency drifts by up to a second over minutes, so raw offsets alone mislead.)

| | per-trial error vs truth (video later than it should be), ms |
|---|---|
| `fileResults[0].startedAt` | 47, 54, 51, 40, 53, 53, 55, 38: min 37, median 52, max 57, spread 17 |
| `EgressInfo.startedAt` | same within 1-15 ms |

- **Biased but steady.** Muxing by startedAt puts video about 50 ms late, with only ±9 ms of spread around
  that bias. Corrected by a constant, the error is well under what anyone notices (about 45 ms audio-early).
- **DTX breaks it.** An earlier run with DTX on (the SDK default for a plain audio track) spread the offsets
  over 860 ms: the audio file's timeline starts at the first packet, which silence suppression delays. Both
  clients publish screen-share audio with `dtx: false`, which must stay that way.
- Within a single recording the offset stays constant to a frame, so one correction per file pair is enough.

## 2. Rollover: overlapping video chunks

Five video chunks: start chunk N+1, wait until it is active, then stop chunk N (`measure.py roll`).

- **Every chunk starts on a keyframe, at the top layer** (3440x1440 from frame 0). A new subscriber makes the
  SFU request a keyframe, so no publisher change is needed. Within a chunk keyframes only come on PLI: chunks
  had 1-2 (the start, plus the one the next chunk's subscription triggered). The very first egress after the
  publisher started got the 1720x720 layer for about 1 s before the SFU moved it up.
- **No gaps.** Boundaries overlap by 6-11 frames (200-370 ms), measured from the content itself (the moving
  window encodes the frame number). Wall-clock overlap from startedAt + pts agreed with the content within
  1-2 frames, so stitching on startedAt costs at most a duplicated or skipped frame or two per boundary.
- Cutting at the new chunk's first frame (its keyframe) makes a clean splice for the clip-time decoder.

## 3. Egress CPU, one 3440x1440@30 share (egress container cgroup, 40 s sample, idle baseline 0)

| Egress | CPU |
|---|---|
| TrackEgress, video passthrough (.webm) | 0.013 cores |
| TrackEgress, audio passthrough (.ogg) | 0.066 cores |
| TrackComposite, H.264 High x264 veryfast, 3440x1440@30 (the composite path then shipped) | 1.24 cores |

Passthrough is about 15x cheaper on this easy content and a fast desktop CPU; the gap grows with harder content
and slower server cores, where x264 cost rises and passthrough cost doesn't (it never decodes).

**Reliability, the composite path (then shipped):** in one run 7 of 15 TrackComposite starts never reached PLAYING (video stuck);
one such handler kept burning a full core for 19 minutes after its stop request, and killing it by hand shut
the whole egress server down. Every TrackEgress start (about 80, after fixing an output-directory permission mistake of the harness) succeeded.

## 4. Clip-time encode (historical): 60 s of 3440x1440@30 VP8 + Opus to H.264 High (x264 `-preset faster -crf 18`) + AAC-LC MP4, 4 CPUs

| Source | Wall time | Output bitrate |
|---|---|---|
| Recorded synthetic screen share (easy) | 15 s | 1.0 Mbps |
| testsrc2 + temporal noise (worst case: film grain) | 36 s | 24.5 Mbps |

Fast desktop cores; expect 1.5-2x longer on typical server cores. Both outputs are H.264 High + AAC-LC, which
both players accept. A hardware encoder (NVENC/VAAPI/QSV) would cut this to a few seconds if waits mattered;
the replay worker and its GPU encoder tiers were removed with the encode path.

## Go/no-go (historical)

**Then: go for egress chunks** (one video TrackEgress per chunk with overlapping rollover, one audio TrackEgress per
share), with three conditions:

1. Screen-share audio keeps `dtx: false` in both clients (it is today).
2. Mux with a constant A/V correction (about -50 ms here). Measure it again with a real client over a real
   network before shipping: the bias could change with jitter-buffer depth under loss.
3. Stitch video chunks at the next chunk's first keyframe using startedAt (±2 frames).

The Go recorder (one process subscribing to both tracks, sync by construction, PLI per chunk) stays the
fallback if the real-network clap test shows an error above about 40 ms or a bias that varies. It removes the
calibration and the rollover API churn but is a new service to own (effort L), so it isn't worth building first.

**Superseded.** The Go recorder was built instead, and is now the only replay path; TrackEgress and
TrackComposite are both gone.
