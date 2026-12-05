"""Drives the replay passthrough proof against a running backend + worker (see proof.sh).

Starts the replay buffer for the synthetic publisher's share, lets it record across several
rollovers, takes a preview snapshot (and range-reads it), makes one clip through
replay/capture-async and one through the synchronous replay/capture, and checks the async clip:
- container/codecs: MP4, H.264 High, AAC-LC, the requested length;
- A/V offset: flash/beep pairs in the clip vs. a TrackComposite of the same tracks recorded at the
  same time (ground truth: one pipeline synced from RTCP sender reports);
- chunk boundaries: the publisher's moving box advances 12 px per frame, so every frame-to-frame
  step around each chunk splice in the clip must be exactly one frame (no gap, no repeat). Steps
  elsewhere are reported too: the synthetic publisher itself now and then repeats or skips a frame
  (the stream-copied snapshot shows the same), so they are not held against the splices;
- audio joins: under the beeps the publisher plays a continuous 440 Hz tone, so its phase, measured
  every 20 ms, must not jump (no gap, repeat or click) within 0.5 s of each audio chunk join;
- A/V flat: the clip's flash-to-beep offsets may spread by at most one frame.
Prints a JSON summary; exits non-zero when a check fails.
"""
import asyncio, json, os, subprocess, sys, time, urllib.request
from datetime import datetime
import numpy as np
from livekit import api

BACKEND = os.environ["BACKEND"]  # http://host:3000
LK_HTTP = os.environ["LK_HTTP"]  # http://livekit:7880
ROOM = os.environ["ROOM"]
PUB = json.load(open(os.environ["PUB_JSON"]))
OUT = os.environ.get("OUT", "/proof")
RECORD_SECONDS = int(os.environ.get("RECORD_SECONDS", "100"))
CLIP_SECONDS = int(os.environ.get("CLIP_SECONDS", "60"))
W = 3440
TRUTH = {"path": None}


def http(method, path, body=None, token=None, headers=None, raw=False):
    req = urllib.request.Request(BACKEND + path, method=method,
                                 data=json.dumps(body).encode() if body is not None else None)
    req.add_header("Content-Type", "application/json")
    if token:
        req.add_header("Authorization", f"Bearer {token}")
    for k, v in (headers or {}).items():
        req.add_header(k, v)
    try:
        with urllib.request.urlopen(req, timeout=600) as r:
            data = r.read()
            return r.status, (data if raw else (json.loads(data) if data else None))
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode()


def log(*a):
    print(time.strftime("%H:%M:%S"), *a, flush=True)


# ---------------------------------------------------------------- analysis (from the spike)

def frames(path):
    out = subprocess.run(["ffprobe", "-v", "error", "-f", "lavfi", "-i", f"movie={path},signalstats",
                          "-show_entries", "frame=pts_time:frame_tags=lavfi.signalstats.YAVG", "-of", "json"],
                         capture_output=True, text=True, check=True).stdout
    return [(float(f["pts_time"]), float(f.get("tags", {}).get("lavfi.signalstats.YAVG", 0)))
            for f in json.loads(out)["frames"]]


def flashes(fr):
    on, prev = [], 0
    for pts, y in fr:
        if y > 200 and prev <= 200:
            on.append(pts)
        prev = y
    return on


def beeps(path):
    pcm = np.frombuffer(subprocess.run(["ffmpeg", "-v", "error", "-i", path, "-map", "0:a:0", "-f", "s16le",
                                        "-ac", "1", "-ar", "48000", "-"], capture_output=True, check=True).stdout,
                        np.int16)
    start = float(subprocess.run(["ffprobe", "-v", "error", "-select_streams", "a:0", "-show_entries",
                                  "stream=start_time", "-of", "csv=p=0", path],
                                 capture_output=True, text=True).stdout.strip() or 0)
    loud = np.flatnonzero(np.abs(pcm.astype(np.int32)) > 3000)
    on, last = [], -10**9
    for i in loud:
        if i - last > 48000 * 0.5:
            on.append(start + i / 48000)
        last = i
    return on


def pcm(path):
    return np.frombuffer(subprocess.run(["ffmpeg", "-v", "error", "-i", path, "-map", "0:a:0", "-f", "s16le",
                                         "-ac", "1", "-ar", "48000", "-"], capture_output=True, check=True).stdout,
                         np.int16).astype(np.float64)


def tone_jumps(path, tone=440.0, block=960):
    """Phase jumps (rad) of the continuous tone between 20 ms blocks, with the block time; beeps skipped."""
    x = pcm(path)
    n = len(x) // block * block
    t = np.arange(n) / 48000
    z = (x[:n] * np.exp(-2j * np.pi * tone * t)).reshape(-1, block).mean(axis=1)
    start = float(subprocess.run(["ffprobe", "-v", "error", "-select_streams", "a:0", "-show_entries",
                                  "stream=start_time", "-of", "csv=p=0", path],
                                 capture_output=True, text=True).stdout.strip() or 0)
    times = start + (np.arange(len(z)) + 1) * block / 48000
    beep = [b for b in beeps(path)]
    level = np.median(np.abs(z))
    out = []
    for k in range(len(z) - 1):
        tk = times[k]
        if any(-0.05 < tk - b < 0.2 for b in beep):
            continue
        jump = float(np.angle(z[k + 1] / z[k])) if abs(z[k]) > 0 and abs(z[k + 1]) > 0 else np.pi
        dip = min(abs(z[k]), abs(z[k + 1])) < 0.7 * level
        out.append((round(abs(jump), 3), round(float(tk), 3), bool(dip)))
    return out


def av_offsets(path):
    """Video minus audio (ms) for each flash/beep pair, nearest within 2.5 s."""
    v, a = flashes(frames(path)), beeps(path)
    out = []
    for t in v:
        m = min(a, key=lambda x: abs(x - t), default=None)
        if m is not None and abs(m - t) < 2.5:
            out.append(round((t - m) * 1000, 1))
    return out


def box_steps(path):
    """Frame-to-frame steps of the moving box, in frames (1 = continuous), with the pts of the later frame."""
    proc = subprocess.Popen(["ffmpeg", "-v", "error", "-i", path, "-vf", "crop=3440:40:0:580,format=gray",
                             "-fps_mode", "passthrough", "-f", "rawvideo", "-"], stdout=subprocess.PIPE)
    size = W * 40
    xs = []
    while True:
        buf = proc.stdout.read(size)
        if len(buf) < size:
            break
        f = np.frombuffer(buf, np.uint8).reshape(40, W)
        m = (np.abs(f.astype(int) - 214) < 10).mean(axis=0) > 0.7
        best, run = None, 0
        for i, v in enumerate(np.append(m, False)):
            if v:
                run += 1
            else:
                if run >= 400 and best is None:
                    best = i - run
                run = 0
        xs.append(best)
    proc.wait()
    pts = [float(f["pts_time"]) for f in json.loads(subprocess.run(
        ["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", "frame=pts_time", "-of", "json",
         path], capture_output=True, text=True, check=True).stdout)["frames"]]
    assert len(pts) == len(xs), (len(pts), len(xs))
    steps = []
    for i, (a, b) in enumerate(zip(xs, xs[1:])):
        if a is None or b is None:
            continue
        steps.append((round(((b - a) % 2840) / 12), pts[i + 1]))
    return steps


def probe(path):
    out = subprocess.run(["ffprobe", "-v", "error", "-show_entries",
                          "stream=codec_type,codec_name,profile,width,height:format=format_name,duration",
                          "-of", "json", path], capture_output=True, text=True, check=True).stdout
    return json.loads(out)


# ---------------------------------------------------------------- run

async def egress_status(lk, egress_id):
    r = await lk.egress.list_egress(api.ListEgressRequest(egress_id=egress_id))
    return r.items[0].status if r.items else None


async def composite_truth(lk, seconds):
    """A TrackComposite of the same tracks for `seconds` (ground truth for A/V). A TrackComposite
    start now and then never reaches PLAYING (see docs/replay-passthrough-spike.md): retried."""
    for attempt in range(5):
        info = await lk.egress.start_track_composite_egress(api.TrackCompositeEgressRequest(
            room_name=ROOM, video_track_id=PUB["video"], audio_track_id=PUB["audio"],
            file_outputs=[api.EncodedFileOutput(filepath=f"/out/proof-truth-{attempt}.mp4")],
            advanced=api.EncodingOptions(width=PUB["w"], height=PUB["h"], framerate=30,
                                         video_codec=api.VideoCodec.H264_HIGH, video_bitrate=8000,
                                         audio_bitrate=128, audio_codec=api.AudioCodec.AAC)))
        for _ in range(100):
            if await egress_status(lk, info.egress_id) == api.EgressStatus.EGRESS_ACTIVE:
                break
            await asyncio.sleep(0.1)
        else:
            log("truth composite did not start, retrying")
            await lk.egress.stop_egress(api.StopEgressRequest(egress_id=info.egress_id))
            continue
        break
    TRUTH["path"] = f"/out/proof-truth-{attempt}.mp4"
    await asyncio.sleep(seconds)
    await lk.egress.stop_egress(api.StopEgressRequest(egress_id=info.egress_id))
    for _ in range(120):
        r = await lk.egress.list_egress(api.ListEgressRequest(egress_id=info.egress_id))
        if r.items and r.items[0].status == api.EgressStatus.EGRESS_COMPLETE:
            return
        await asyncio.sleep(0.5)


async def main():
    results, ok = {}, True
    st, login = http("POST", "/api/auth/login", {"username": "admin", "password": "Admin123!@#"})
    assert st in (200, 201), (st, login)
    token = login["accessToken"]

    st, started = http("POST", "/api/livekit/replay/start",
                       {"channelId": ROOM, "videoTrackId": PUB["video"], "audioTrackId": PUB["audio"]}, token)
    log("replay/start", st, started)
    assert st == 201, started

    lk = api.LiveKitAPI(LK_HTTP, os.environ["LK_KEY"], os.environ["LK_SECRET"])
    # Ground truth for the last part of the recording, which the clip covers
    truth_task = asyncio.create_task(asyncio.sleep(0))
    await asyncio.sleep(max(0, RECORD_SECONDS - CLIP_SECONDS - 10))
    truth_task = asyncio.create_task(composite_truth(lk, CLIP_SECONDS + 10))
    await asyncio.sleep(CLIP_SECONDS + 10)

    st, info = http("GET", "/api/livekit/replay/session-info", token=token)
    log("session-info", st, info)
    results["session_info"] = info
    ok &= info.get("recording") == "passthrough"

    t0 = time.time()
    st, snap = http("POST", "/api/livekit/replay/preview/snapshot", {}, token)
    log("snapshot", st, snap, f"{time.time() - t0:.1f}s")
    assert st == 201, snap
    results["snapshot"] = {**snap, "seconds_to_make": round(time.time() - t0, 1)}
    st, part = http("GET", f"/api/livekit/replay/preview/snapshot/{snap['snapshotId']}", token=token,
                    headers={"Range": "bytes=0-1023"}, raw=True)
    results["snapshot_range_status"] = st
    ok &= st == 206 and len(part) == 1024
    st, full = http("GET", f"/api/livekit/replay/preview/snapshot/{snap['snapshotId']}", token=token, raw=True)
    open(f"{OUT}/snapshot.webm", "wb").write(full)
    results["snapshot_probe"] = probe(f"{OUT}/snapshot.webm")

    end = int(snap["durationSeconds"])
    t0 = time.time()
    st, job = http("POST", "/api/livekit/replay/capture-async",
                   {"destination": "library", "snapshotId": snap["snapshotId"],
                    "startSeconds": end - CLIP_SECONDS, "endSeconds": end}, token)
    log("capture-async", st, job)
    assert st == 202, job
    clip = None
    for _ in range(600):
        st, clips = http("GET", "/api/livekit/clips", token=token)
        if st == 200 and clips:
            clip = clips[0]
            break
        await asyncio.sleep(1)
    assert clip, "async clip never appeared"
    results["async_clip_seconds"] = round(time.time() - t0, 1)
    log("async clip", clip, f"{results['async_clip_seconds']}s")
    st, mp4 = http("GET", f"/api/file/{clip['fileId']}", token=token, raw=True)
    assert st == 200, st
    open(f"{OUT}/clip.mp4", "wb").write(mp4)

    t0 = time.time()
    st, sync_clip = http("POST", "/api/livekit/replay/capture",
                         {"destination": "library", "startSeconds": 0, "endSeconds": 20}, token)
    results["sync_capture"] = {"status": st, "body": sync_clip, "seconds": round(time.time() - t0, 1)}
    log("sync capture", st, sync_clip)
    ok &= st == 201

    # Where the clip's chunk splices are: each video chunk's startedAt (what the backend plans with)
    # against the snapshot's start; the clip is the snapshot's last CLIP_SECONDS.
    eg = await lk.egress.list_egress(api.ListEgressRequest(room_name=ROOM))
    starts = sorted(i.started_at for i in eg.items
                    if i.status == api.EgressStatus.EGRESS_COMPLETE and i.track.track_id == PUB["video"])
    snap_start_ns = int(datetime.fromisoformat(snap["bufferStartTime"]).timestamp() * 1000) * 10**6
    clip_from = end - CLIP_SECONDS
    splices = [round((s - snap_start_ns) / 1e9 - clip_from, 3) for s in starts]
    splices = [s for s in splices if 0.5 < s < CLIP_SECONDS - 0.5]
    audio_starts = sorted(i.started_at for i in eg.items
                          if i.status == api.EgressStatus.EGRESS_COMPLETE and i.track.track_id == PUB["audio"])
    audio_joins = [round((s - snap_start_ns) / 1e9 - clip_from, 3) for s in audio_starts]
    audio_joins = [s for s in audio_joins if 0.5 < s < CLIP_SECONDS - 0.5]

    # Timestamp of each chunk file's first packet (the plan splices there); the stop deletes them
    import glob
    results["chunk_first_packet_s"] = {
        os.path.basename(f): subprocess.run(["ffprobe", "-v", "error", "-show_entries", "format=start_time",
                                             "-of", "csv=p=0", f], capture_output=True, text=True).stdout.strip()
        for f in sorted(glob.glob("/out/*/v-*.webm"))}

    # Keep the chunk files (and their egress sidecars) for boundary analysis; the stop deletes them
    import shutil
    os.makedirs(f"{OUT}/chunks", exist_ok=True)
    for f in sorted(glob.glob("/out/*/v-*.webm*") + glob.glob("/out/*/a-*.ogg*")):
        shutil.copy(f, f"{OUT}/chunks/")
    results["chunk_egress"] = [
        {"id": i.egress_id, "started_at": i.started_at, "file_started_at": [r.started_at for r in i.file_results],
         "file": [r.filename for r in i.file_results]}
        for i in eg.items if i.track.track_id in (PUB["video"], PUB["audio"])]

    await truth_task
    st, stopped = http("POST", "/api/livekit/replay/stop", {}, token)
    log("replay/stop", st)
    await lk.aclose()

    p = probe(f"{OUT}/clip.mp4")
    results["clip_probe"] = p
    v = next(s for s in p["streams"] if s["codec_type"] == "video")
    a = next((s for s in p["streams"] if s["codec_type"] == "audio"), {})
    ok &= v["codec_name"] == "h264" and v["profile"] == "High" and a.get("codec_name") == "aac" and a.get("profile") == "LC"
    ok &= abs(float(p["format"]["duration"]) - CLIP_SECONDS) < 1.0

    truth = av_offsets(TRUTH["path"])
    clip_offsets = av_offsets(f"{OUT}/clip.mp4")
    results["av"] = {
        "truth_ms": truth,
        "clip_ms": clip_offsets,
        "error_ms": [round(c - float(np.median(truth)), 1) for c in clip_offsets] if truth else None,
    }
    if truth and clip_offsets:
        errors = results["av"]["error_ms"]
        results["av"]["spread_ms"] = round(max(errors) - min(errors), 1)
        ok &= max(abs(e) for e in errors) <= 40 and max(errors) - min(errors) <= 1000 / 30 + 1
    else:
        ok = False

    jumps = tone_jumps(f"{OUT}/clip.mp4")
    bad = [(j, t, d) for j, t, d in jumps if j > 0.3 or d]
    near = {str(b): [(j, t) for j, t, d in jumps if abs(t - b) <= 0.5 and (j > 0.3 or d)] for b in audio_joins}
    results["audio_joins"] = {
        "joins_in_clip_s": audio_joins,
        "blocks_checked": len(jumps),
        "max_phase_jump_rad_within_500ms_of_each_join": {
            str(b): max([j for j, t, d in jumps if abs(t - b) <= 0.5], default=None) for b in audio_joins},
        "discontinuities_near_joins": near,
        "discontinuities_whole_clip": bad[:20],
    }
    ok &= len(audio_joins) >= 2 and not any(near.values()) and all(
        v is not None for v in results["audio_joins"]["max_phase_jump_rad_within_500ms_of_each_join"].values())

    steps = box_steps(f"{OUT}/clip.mp4")
    values = [s for s, _ in steps]
    hist = {str(k): int(v) for k, v in zip(*np.unique(values, return_counts=True))}
    at_splices = {str(b): [s for s, t in steps if abs(t - b) <= 0.2] for b in splices}
    results["boundaries"] = {
        "splices_in_clip_s": splices,
        "steps_within_200ms_of_each_splice": at_splices,
        "frame_steps_histogram_whole_clip": hist,
        "frames_checked": len(steps) + 1,
    }
    ok &= len(splices) >= 2 and all(v and set(v) == {1} for v in at_splices.values())

    results["ok"] = bool(ok)
    print(json.dumps(results, indent=1, default=str))
    sys.exit(0 if ok else 1)


asyncio.run(main())
