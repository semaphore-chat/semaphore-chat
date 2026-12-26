# Replay Buffer

Continuous screen recording during screen share sessions, allowing users to retroactively capture highlights — similar to NVIDIA ShadowPlay or OBS Replay Buffer.

## How it works

1. User enables replay buffer while screen sharing
2. The replay recorder joins the room as a hidden subscriber and writes the share's H.264 video, as received, and its audio (transcoded live to AAC-LC) into 30-second chunks (10-300 s with `REPLAY_CHUNK_SECONDS`), so the video is never re-encoded
3. User clicks "Capture Replay" to save the last 1, 2, 5, or 10 minutes
4. The backend joins the chunks with FFmpeg (stream copy, no re-encoding) into a single MP4

```mermaid
graph TD
    Browser["Browser<br/>(H.264 Screen Share)"] -->|WebRTC| LiveKit["LiveKit Server"]
    LiveKit -->|"H.264 + Opus"| Recorder["Replay Recorder<br/>(hidden subscriber)"]
    Recorder -->|"Matroska chunks<br/>(H.264 + AAC)"| Storage["Shared Storage<br/>/replay-segments/"]
    Storage -->|Read chunks| Backend["Semaphore Chat Backend"]
    Backend -->|"FFmpeg concat<br/>(stream copy)"| Replays["Saved Replays<br/>/replays/"]
    Backend -->|File record| PostgreSQL[(PostgreSQL)]
```

## Key details

- **Recording**: the replay recorder (`recorder/`, its own image) joins each shared room as a hidden participant. It requests the top simulcast layer and subscribes to the share's audio, so recording costs a fraction of a CPU core per share.
- **Codec**: replay records H.264 screen shares only. Every client publishes screen shares as H.264 (VP8 only as a backup codec for old viewers); a share whose video is not H.264 is refused with HTTP 422 `REPLAY_UNSUPPORTED_CODEC`. A share whose codec LiveKit has not listed yet starts normally, and the recorder's first chunk settles it.
- **Chunks**: Matroska files (`.mkv`) with H.264 video and AAC-LC audio, written as `.part` and renamed when a chunk closes. Each chunk starts on a keyframe, and the recorder asks the sharer for one every 4 seconds (`RECORDER_KEYFRAME_SECONDS`), so trims and clips start quickly; chunks join with a plain concat list, so no frame is re-encoded.
- **Clips**: the backend stream-copies the selected chunks into an MP4 (H.264 as published plus AAC-LC, `faststart`), starting at the asked-for time rather than the keyframe before it. A `replay-clip` job makes a posted clip; a download (`replay/stream`) is copied in the request, two at a time per replica.
- **Preview**: the trim preview copies no media. `POST replay/preview/snapshot` links the buffer's chunks and writes only an MP4 index and a list of which bytes come from which chunk; `GET replay/preview/snapshot/:id` answers ranges straight from the chunks. The recorder writes a small index (`c-<seq>.idx`) beside each chunk so the backend needn't read through it; without one it still works, more slowly. A preview shows what is indexed of the chunk being recorded, so it can end about 2 seconds behind; a "last N minutes" capture also reads the frames written after the index.
- **Upgrading**: update the recorder and the backend together. Previews open during the upgrade expire; opening the preview again makes a new one.
- **Storage**: a ReadWriteMany volume shared by the recorder and the backend, at the backend's `REPLAY_SEGMENTS_PATH`. Cleanup: while a share runs, the backend deletes (every 5 minutes) the chunks older than the newest 12.5 minutes of recorded media (the 10-minute buffer plus a margin), and finished chunk files from before them that have no record; the stop path and a recorder event delete a session's directory; an hourly orphan sweep deletes directories no active session references; the backend tidies snapshot and clip work files itself. A preview adds under 1 MB; on storage without hard links it copies the chunks instead, which is slow (logged).
- **Access control**: `ENABLE_REPLAY_BUFFER` permission + per-user storage quota (default 50 GB; clips count toward it)
- **LiveKit setting**: `video.codec_regression_threshold: 1`. Screen shares are H.264 with a VP8 backup; with LiveKit's default (5), one older viewer in a small call moves the whole share to VP8 and its replay stops.

## Clips an app uploads

!!! note "Not in a release yet"
    This is on the main branch, not in 0.18.0.

The server also takes a clip an app made itself, with no recorder involved:

1. `POST /file-upload` with `resourceType=REPLAY_CLIP`. MP4 only, under the server's "Max file size" and the person's
   storage quota.
2. `POST /livekit/clips` with the `fileId`, an optional `channelId` (the voice channel of the call) and `name`,
   `hasVoices`, and where to post it besides the library. The server checks with ffprobe that the file has one H.264
   video track, at most one Opus or AAC sound track, and is at most 20 minutes long. Asking again for the same file
   returns the same clip and posts nothing twice. A repeat with a different `name` or `hasVoices` keeps the first
   values; the response shows the stored ones.

The length limit counts the times of all the file's packets, not the number in its header. The clip's listed length
leaves out what an MP4 edit list hides at the front, counted from the keyframe before the start. Nothing is decoded, so the check doesn't promise that every frame
plays.

A clip the desktop app records on the computer starts and ends exactly where chosen, through such an edit list. The sound
outside the chosen part is silence. **The picture is not cut there: the file still holds the video from the keyframe
before the chosen start: up to 4 s of it, or longer if nothing on screen was changing.** Players don't show it, but anyone with the file can get it out with a video
tool.

Clips are checked one at a time, like other uploads. A `503` (retryable) means the server is busy: ask again. A `422`
about the file releases the upload and its storage at once. After any other refusal the upload stays. Two error codes
tell an app what a refusal was about: `CLIP_UPLOAD_NOT_FOUND` (the upload is gone, so the file has to be sent again)
and `CLIP_DESTINATION_REFUSED` (a new clip can't be posted where asked; the library still takes it).

With a `channelId` the person needs permission to capture replays in that channel at the time of the request. Without
one (a DM call), no capture permission is checked. Posting needs the same permissions as sharing any clip. An upload
can be attached to a message only once it is a clip. One that is never registered is released after seven days.

`hasVoices` means anyone's voice is in the clip, the uploader's own microphone included. It is what the app says; the server can't check it. Public settings report `apiLevel` 2 or higher on a server
that takes these uploads.
