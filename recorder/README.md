# Replay recorder

Records H.264 screen shares for replay. For each share the backend asks for, the recorder joins the LiveKit room as a **hidden** subscriber (other clients don't see it in the participant list) and subscribes to the sharer's video, on the top simulcast layer, and to its audio as plain Opus (RED is not negotiated). It writes the video as received and the audio transcoded live to AAC, into Matroska chunks, with no video transcode. The backend serves replays from those chunks.

It is a small Go service, `cmd/recorder`. It takes its work from Redis, so any number of replicas can run: exactly one replica records each share, and when a replica stops, its recordings move to another.

## How a recording is made

- **One clock.** Each track's RTP time is mapped to the sender's clock through its **first** RTCP sender report. Later reports are only measured, as drift: video and audio stay on the mapping receivers lip-sync by, so the recording's A/V matches what viewers saw. Media that arrives before a track's first report waits for it. If a track's first report hasn't come within 15 s, every track is mapped by arrival time instead. The chunk events carry `sync=arrival` in that case.
- **Frames.** Packets are reordered (NACK retransmissions get up to 1 s for video and 300 ms for audio). Padding-only packets (the SFU's bandwidth probes) are dropped and don't count as loss. Each packet's sequence number is shifted by the padding older than it, so a retransmission of a packet sent before a probe still lands in its own slot. A frame that can't be completed is dropped, and so is every video frame after it until the next keyframe. A fragmented H.264 NAL unit that another NAL unit cuts off (an SFU layer switch mid-frame) is dropped and counted as a cut. After a loss, the recorder sends a PLI at once and repeats it every 500 ms until a keyframe arrives.
- **Chunks.** A chunk starts on a keyframe. It rolls over on the first keyframe after the chunk length. If none comes within 2 s of that, the recorder sends a PLI, and repeats it every 2 s while the chunk is overdue. A chunk also rolls over at once on a keyframe of another size (a layer switch). Chunks don't overlap: each chunk's duration is the next chunk's start minus its own. So the chunks join with a plain ffconcat that uses `duration` lines, with no gap and no repeat.
- **Files.** `<dir>/c-<seq>.mkv`, written as `.part` and renamed when the chunk closes. A chunk never overwrites a file: if a sequence number's file exists, that number is skipped. A chunk that fails to write is removed and not reported. A finished chunk whose report fails (a Redis error) stays pending and is retried in order, every 2 s and at each chunk close, until it is reported or the lease is lost. Video is track 1 (H.264, every keyframe carrying its SPS and PPS). Audio, when the share has it, is track 2 (AAC-LC, 48 kHz stereo).
- **Index.** Beside each chunk goes `c-<seq>.idx`, a list of where each frame's bytes are (below).
- **H.264 only.** The recorder records H.264 shares; any other video codec, or non-Opus audio, ends the recording with a `failed` event, `code=unsupported_codec`. The chunks are made to be joined and copied into an MP4 without re-encoding:
  - A chunk also rolls over on a keyframe with other parameter sets, so each chunk has one decoder configuration. A keyframe must carry its own SPS and PPS: the SFU can splice simulcast layers, whose parameter sets share ids, so a bare IDR is dropped and a keyframe asked for.
  - Only the top simulcast layer is recorded. A keyframe of at most half the area of the chunk's picture (before the first chunk: of the size the track was published with) and the same shape is a lower layer: video is left out until the top layer is back (audio goes on), and a PLI is sent every 2 s meanwhile. If it stays smaller for 15 s, or its shape changes, the share itself changed size and a new chunk starts.
  - A PLI is sent when no keyframe has come for `RECORDER_KEYFRAME_SECONDS`, so a clip cut by copying starts within that of where it was asked for, and a player has little to decode before the first picture. The keyframe is in the sharer's own stream, so live viewers of that layer receive it too: at a fixed bitrate it costs a little picture quality, and a still screen uses more data (about 1.6 Mbit/s instead of 0.6 at 10 s, for still text at 3440x1440).
  - Audio is transcoded live to AAC-LC (160 kbit/s) by an FFmpeg child process per share (`RECORDER_FFMPEG`; the image ships a minimal static LGPL build with its source under `/licenses/ffmpeg`). Its input is made continuous (lost packets and DTX are filled with silent Opus frames), so each AAC frame's RTP time follows from its index, and the encoder's delay (64 samples) is subtracted. Gaps in a chunk's audio (a muted track) are filled with silent AAC frames, so the audio covers the chunk. If the encoder fails it is restarted after 1 s, doubling up to 30 s while it keeps failing, and the audio is dropped meanwhile (the chunk's is filled with silence). Gaps of up to 60 s are filled with silence in the encoder's input; after a longer one it restarts. The recorder logs a warning at start if it can't run the encoder, and H.264 shares then record without audio.
- **Failures.** A panic in a recording's own code fails that recording (a `failed` event; retried like any failure), not the recorder.

## Chunk index

`c-<seq>.idx` lets a reader find every frame of `c-<seq>.mkv` without walking the file. All integers are little-endian.

| Part | Size | Content |
|---|---|---|
| header | 8 bytes | `SRIDX`, two zero bytes, then the version byte, `1`. The version changes when the header or the record layout does: ignore an index with a version you don't know. |
| record | 20 bytes each, one per frame, in file order | see below |

| Record field | Type | Content |
|---|---|---|
| offset | u64 | Where the frame's bytes start in the `.mkv` (after the SimpleBlock header). |
| size | u32 | The frame's size in bytes. |
| ms | u32 | The frame's time in milliseconds from the chunk's start. |
| track | u8 | 1 video, 2 audio. |
| flags | u8 | Bit 0: keyframe (set on every audio frame). |
| reserved | u16 | 0. |

- **While a chunk is open,** its new frames are synced and then indexed every 2 s, so a record never points at bytes that haven't reached storage. The index is synced after each append, so another host reading shared storage sees the new records without waiting for the operating system to write them out.
- **A finished chunk's** index is completed before the `.mkv` gets its final name.
- **The index is best effort and never affects recording,** with one exception: when syncing the chunk's media reports lost data (an I/O error, a full disk or quota), the chunk fails as it would for a failed write. A chunk may have no index, or one that stops short of its end: when writing or syncing fails, when storage doesn't answer within 2 s as the chunk closes, or after a crash. A reader must drop a partial last record and any record that ends past the `.mkv`'s size, and should treat anything else that looks wrong (an unknown track, offsets or times going backwards within a track) as a reason to walk the chunk.
- **Names.** The index is `c-<seq>.idx` whether the chunk is `.mkv` or still `.mkv.part`, so recovering a chunk after a crash leaves it valid. An existing index is never overwritten while its chunk exists; one left without its chunk is replaced. A removed chunk's index is removed with it.

The backend's test fixtures (`backend/test/fixtures/replay-chunks`) come from this writer: `recorder/scripts/fixtures.sh`.

## Redis contract

All keys start with `replay:rec:` (`RECORDER_KEY_PREFIX`).

| Key | Who writes it | What it is |
|---|---|---|
| `want` (hash) | backend | session id → spec JSON (below). Set an entry to start a recording; delete it to stop one. |
| `changed` (pub/sub) | backend | Publish after changing `want`, so recorders act at once instead of at their next poll (every 2 s). |
| `lease:<session>` | recorder | Id of the recorder holding the session (10 s, renewed every 2 s). A recorder that can't renew stops recording 4 s after its last renewal, before the lease can expire and another recorder take it. The value `ended` means the share ended on its own; nobody claims it again until it expires (1 h). |
| `seq:<session>` | recorder | Chunk sequence counter, continued by whichever recorder holds the session. |
| `epoch:<session>` | recorder | `<unix ns> <sync>`: the session's timeline zero (the first chunk's start) and the clock it is on. |
| `open:<session>` | recorder | The chunk being written, or, while reports are pending, the oldest unreported chunk. After a crash, the next owner renames its `.part` if there is one and reports it with `recovered=true` and no duration (read it from the file). |
| `events` (stream) | recorder | What happened (below), capped at about 10000 entries. |

A recorder writes `open:<session>` and events only while it holds the session's lease, which is checked in the same Redis script. So a recorder that lost its lease can't touch the new owner's state or report a chunk that overlaps the new owner's. It drops its last chunk instead.
| `node:<recorder>` | recorder | Heartbeat `{active, capacity}`, 15 s TTL. |

Spec:

```json
{"sessionId": "…", "room": "…", "participantIdentity": "…", "videoTrackSid": "TR_…",
 "audioTrackSid": "TR_… (optional)", "dir": "relative/to/the/output/path", "chunkSeconds": 30}
```

Events (stream fields, all strings):

| `type` | Fields | Meaning |
|---|---|---|
| `started` | | The first chunk opened. |
| `chunk` | `seq`, `file` (in `dir`), `startSeconds` (from the epoch), `durationSeconds` (absent if recovered), `width`, `height`, `hasAudio`, `sync` (`sr` or `arrival`), `epochSync`, `recovered`, `codec` (`h264`), `audioCodec` (`aac`, when `hasAudio`), `spsHash` (H.264: identifies the chunk's parameter sets; chunks with the same one can be joined into one track) | A chunk is complete. If `sync` differs from `epochSync` (another recorder took over and had to use the other clock), `startSeconds` is off by the difference between the sender's clock and the recorder's: treat the chunk as the start of a new segment, not a continuation. |
| `ended` | `reason`: `stopped` (removed from `want`), `unpublished`, `left` | The recording is over. On `unpublished` or `left`, remove the session from `want`. |
| `failed` | `error`, `code` (`unsupported_codec` when the share's codec can't be recorded) | The recording couldn't run (e.g. the track isn't in the room). It is retried every 10 s while it stays in `want`. |

Every event also carries `sessionId` and `recorder`. When a recorder shuts down or loses its lease, it emits nothing: another replica picks the session up and continues the sequence. The backend sees this as a gap in time between two chunks.

## Configuration

| Env | Default | |
|---|---|---|
| `LIVEKIT_URL`, `LIVEKIT_API_KEY`, `LIVEKIT_API_SECRET` | required | The recorder makes its own join tokens. |
| `REDIS_URL` or `REDIS_HOST`, `REDIS_PORT`, `REDIS_PASSWORD`, `REDIS_DB` | `localhost:6379` | |
| `RECORDER_OUTPUT_PATH` | `/recordings` | The spec's `dir` is under this path. It must be the volume the backend reads. |
| `RECORDER_MAX_SESSIONS` | 8 | Recordings per replica. Each takes about 5% of a CPU core and 50-70 MiB at a 3 Mbit/s share. |
| `RECORDER_ID` | hostname | |
| `RECORDER_HTTP_PORT` | 8090 | `/healthz`, `/readyz` (Redis reachable), `/metrics` (Prometheus, `recorder_*`). |
| `RECORDER_REPORT_WAIT_SECONDS` | 15 | How long to wait for a first sender report before mapping by arrival time. |
| `RECORDER_KEYFRAME_SECONDS` | 4 | Ask for a keyframe when none has come for this long (0: off). |
| `RECORDER_FFMPEG` | `/ffmpeg` | The FFmpeg binary for the live AAC encoder. |
| `LOG_LEVEL` | info | JSON logs on stdout. |

In the Helm chart it is `recorder.enabled` (off by default; it needs `replayStorage.enabled`). With `networkPolicy.enabled`, the recorder accepts no ingress except a metrics scraper (`networkPolicy.extraRecorderFrom`). Its egress can be limited with `networkPolicy.recorderEgress` (opt-in) to DNS, Redis, and the LiveKit peers you list. In Docker Compose it is the `passthrough` profile: `docker compose --profile passthrough up -d --build recorder`.

## Development (Docker only)

```sh
recorder/scripts/test.sh                  # gofmt, go vet, golangci-lint, go test with Redis and ffprobe
docker build -t semaphore-recorder:e2e recorder
recorder/e2e/run.sh <name>                # end-to-end: LiveKit, a synthetic share, Redis, the image
recorder/e2e/run.sh <name>                # H.264 share from headless Chromium (PUB=chromium)
```

`e2e/run.sh` starts a local LiveKit server, Redis, a synthetic 3440x1440 screen share with audio (`e2e/pub.py`: a flash and a beep at the same capture instant every 5 s, over a continuous tone), and the recorder image. It asks for a recording through Redis, as the backend does, and stops it the same way. Then `e2e/analyze.py` joins the chunks with a plain ffconcat and reports, with a pass/fail verdict:

- A/V against the flash and beep. The criterion is that A/V is flat: spread within one frame (33 ms). The offset itself is information; it is the sender's.
- Frame steps and tone continuity at the joins.
- Sender-report drift.
- CPU and memory.
- Whether a second client could see the recorder.

With `PUB=chromium`, the share is H.264 simulcast from headless Chromium with livekit-client (`e2e/pub.mjs`, 2560x1440), as the web client publishes it. Each frame carries its draw index as a binary strip, which gives A/V and timing at the joins even when the encoder drops frames. The run turns the top layer off for 10 s and resizes the share near the end, and the analysis also checks the H.264 rules: AAC audio in every chunk, a keyframe at least every 11 s, no chunk at a lower layer's size, the gap left out and the top layer's return placed in time, and a chunk at the new size. `LK_PORT` and `RTC_PORTS` move LiveKit off its default ports.

The output directory holds logs with network addresses. It is git-ignored; don't publish it.
