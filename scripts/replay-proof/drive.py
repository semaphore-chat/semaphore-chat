"""Drives the replay passthrough proof against a running backend, worker and recorder (see proof.sh).

Starts the replay buffer for the synthetic publisher's share, lets the recorder write several
chunks, takes a preview snapshot (and range-reads it), makes one clip through the synchronous
replay/capture, then queues one through replay/capture-async and ends the share right away (the
stop deletes the session's directory while the clip is queued or encoding: the clip must still be
saved), and checks the async clip:
- container/codecs: MP4, H.264 High, AAC-LC, the requested length;
- A/V flat: the publisher flashes and beeps from the same capture instant every 5 s; the clip's
  flash-to-beep offsets may spread by at most one frame (33 ms). The offset itself is reported for
  information only: the recorder lines audio and video up by the publisher's sender reports, like
  the viewers do, so it reproduces whatever offset the publisher's reports carry;
- chunk joins: the publisher's moving box advances 12 px per frame, so every frame-to-frame step
  within 200 ms of each join in the clip must be exactly one frame (no gap, no repeat). Steps
  elsewhere are reported too: the synthetic publisher itself now and then skips a frame;
- audio at the joins: under the beeps the publisher plays a continuous 440 Hz tone, so its phase,
  measured every 20 ms, must not jump or dip within 0.5 s of each join.
The joins come from the snapshot's ffconcat list (each chunk's duration). It also downloads the last
minute through replay/stream (an MP4 of about that length).

With CODEC=h264 the share is H.264 and the clips are stream copies, not encodes: the clip and the
download must keep the published H.264 profile (the chunks') and carry an edit list on both tracks
(the packets from the keyframe before the start to the start are hidden), and the preview is an MP4.
Prints a JSON summary; exits non-zero when a check fails.
"""
import asyncio, glob, json, os, shutil, subprocess, sys, time, urllib.request
import numpy as np

BACKEND = os.environ["BACKEND"]  # http://host:3000
ROOM = os.environ["ROOM"]
PUB = json.load(open(os.environ["PUB_JSON"]))
OUT = os.environ.get("OUT", "/proof")
RECORD_SECONDS = int(os.environ.get("RECORD_SECONDS", "100"))
CLIP_SECONDS = int(os.environ.get("CLIP_SECONDS", "60"))
CODEC = os.environ.get("CODEC", "vp8")
W = 3440
# One frame at 30 fps
FRAME_MS = 1000 / 30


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


def edit_lists(path):
    """The MP4's edit lists, [(segment duration, media time), ...] per track."""
    import struct
    d = open(path, "rb").read()
    lists, i = [], d.find(b"elst")
    while i >= 0:
        version, n = d[i + 4], struct.unpack(">I", d[i + 8:i + 12])[0]
        size, fmt = (20, ">Qq") if version == 1 else (12, ">Ii")
        lists.append([struct.unpack(fmt, d[i + 12 + k * size:i + 12 + k * size + (16 if version == 1 else 8)])
                      for k in range(n)])
        i = d.find(b"elst", i + 4)
    return lists


def decodes(path):
    """Decode the whole file; the decoders' complaints (none = it plays). The null muxer's own
    complaints about repeated timestamps (WebM's are in ms) are not about the file playing."""
    err = subprocess.run(["ffmpeg", "-v", "error", "-i", path, "-f", "null", "-"],
                         capture_output=True, text=True).stderr
    return "\n".join(l for l in err.splitlines() if not l.startswith("[null @"))[-2000:]


def check_mp4(path, length, profile):
    """Codecs, profile and length of a clip or download; with CODEC=h264 the copy's edit lists."""
    p = probe(path)
    v = next(s for s in p["streams"] if s["codec_type"] == "video")
    a = next((s for s in p["streams"] if s["codec_type"] == "audio"), {})
    out = {"video": [v["codec_name"], v.get("profile"), v.get("width"), v.get("height")],
           "audio": [a.get("codec_name"), a.get("profile")], "duration": float(p["format"]["duration"])}
    ok = v["codec_name"] == "h264" and v.get("profile") == profile and a.get("codec_name") == "aac" \
        and a.get("profile") == "LC" and abs(out["duration"] - length) < 1.0
    if CODEC == "h264":
        out["edit_lists"] = edit_lists(path)
        ok &= len(out["edit_lists"]) == 2 and all(e and e[-1][1] >= 0 for e in out["edit_lists"])
    out["ok"] = bool(ok)
    return out


def video_packets(path):
    """(pts, keyframe) of every video packet, edit lists applied."""
    out = subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
                          "packet=pts_time,flags", "-of", "csv=p=0", path],
                         capture_output=True, text=True, check=True).stdout.split()
    return [(float(l.split(",")[0]), "K" in l.split(",")[1]) for l in out]


def probe(path):
    out = subprocess.run(["ffprobe", "-v", "error", "-show_entries",
                          "stream=codec_type,codec_name,profile,width,height:format=format_name,duration",
                          "-of", "json", path], capture_output=True, text=True, check=True).stdout
    return json.loads(out)


# ---------------------------------------------------------------- run

def concat_durations(snapshot_id):
    """Each chunk's duration in the snapshot's ffconcat list (read before the stop deletes it)."""
    paths = glob.glob(f"/out/_replay-work/snapshots/*/{snapshot_id}/plan.ffconcat")
    assert paths, "snapshot plan not found"
    return [float(line.split()[1]) for line in open(paths[0]) if line.startswith("duration ")]


async def main():
    results, ok = {}, True
    st, login = http("POST", "/api/auth/login", {"username": "admin", "password": "Admin123!@#"})
    assert st in (200, 201), (st, login)
    token = login["accessToken"]

    st, started = http("POST", "/api/livekit/replay/start",
                       {"channelId": ROOM, "videoTrackId": PUB["video"], "audioTrackId": PUB["audio"]}, token)
    log("replay/start", st, started)
    assert st == 201, started
    await asyncio.sleep(RECORD_SECONDS)

    st, info = http("GET", "/api/livekit/replay/session-info", token=token)
    log("session-info", st, info)
    results["session_info"] = info
    ok &= info.get("hasActiveSession") is True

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
    preview = f"{OUT}/snapshot.{'mp4' if CODEC == 'h264' else 'webm'}"
    open(preview, "wb").write(full)
    results["snapshot_probe"] = probe(preview)
    # The preview plays: the whole file decodes, in the codec's container
    results["snapshot_decode_errors"] = decodes(preview)
    ok &= not results["snapshot_decode_errors"]
    ok &= ("mp4" if CODEC == "h264" else "webm") in results["snapshot_probe"]["format"]["format_name"]
    durations = concat_durations(snap["snapshotId"])
    results["snapshot_chunks_s"] = durations
    # The live end: the snapshot includes what the recorder has written of the open chunk
    results["snapshot_behind_live_s"] = round(RECORD_SECONDS - sum(durations), 1)

    end = int(snap["durationSeconds"])
    clip_from = max(0, end - CLIP_SECONDS)

    t0 = time.time()
    st, sync_clip = http("POST", "/api/livekit/replay/capture",
                         {"destination": "library", "startSeconds": 0, "endSeconds": 20}, token)
    results["sync_capture"] = {"status": st, "body": sync_clip, "seconds": round(time.time() - t0, 1)}
    log("sync capture", st, sync_clip)
    ok &= st == 201

    # The chunk joins in the clip's timeline
    joins, t = [], 0.0
    for d in durations[:-1]:
        t += d
        joins.append(round(t - clip_from, 3))
    joins = [j for j in joins if 0.5 < j < CLIP_SECONDS - 0.5]

    # Keep the chunk files for later analysis; the stop deletes them
    os.makedirs(f"{OUT}/chunks", exist_ok=True)
    for f in sorted(glob.glob("/out/*/c-*.webm") + glob.glob("/out/*/c-*.mkv")):
        shutil.copy(f, f"{OUT}/chunks/")
    # A copy keeps the published profile; the worker encodes High
    chunk_files = sorted(glob.glob(f"{OUT}/chunks/c-*"))
    profile = "High"
    if CODEC == "h264":
        profile = next(s.get("profile") for s in probe(chunk_files[0])["streams"] if s["codec_type"] == "video")
    results["expected_profile"] = profile

    # The last minute as a download (replay/stream)
    t0 = time.time()
    st, dl = http("GET", "/api/livekit/replay/stream?durationMinutes=1", token=token, raw=True)
    results["download"] = {"status": st, "seconds": round(time.time() - t0, 1)}
    log("download", st, results["download"]["seconds"], "s")
    ok &= st == 200
    if st == 200:
        open(f"{OUT}/download.mp4", "wb").write(dl)
        results["download"].update(check_mp4(f"{OUT}/download.mp4", 60, profile))
        ok &= results["download"]["ok"]

    # Queue the clip, then end the share at once: the stop deletes the session's directory
    # while the clip waits for (or is in) the worker
    t0 = time.time()
    st, job = http("POST", "/api/livekit/replay/capture-async",
                   {"destination": "library", "snapshotId": snap["snapshotId"],
                    "startSeconds": clip_from, "endSeconds": end}, token)
    log("capture-async", st, job)
    assert st == 202, job
    st, stopped = http("POST", "/api/livekit/replay/stop", {}, token)
    log("replay/stop", st, f"{time.time() - t0:.1f}s after the capture")
    results["session_dir_gone_after_stop"] = not os.path.exists(f"/out/{started['sessionId']}")
    ok &= results["session_dir_gone_after_stop"]
    clip = None
    for _ in range(600):
        st, clips = http("GET", "/api/livekit/clips", token=token)
        if st == 200:
            clip = next((c for c in clips if c["id"] != sync_clip.get("clipId")), None)
            if clip:
                break
        await asyncio.sleep(1)
    results["async_clip_after_stop"] = bool(clip)
    assert clip, "async clip never appeared"
    results["async_clip_seconds"] = round(time.time() - t0, 1)
    log("async clip", clip, f"{results['async_clip_seconds']}s")
    st, mp4 = http("GET", f"/api/file/{clip['fileId']}", token=token, raw=True)
    assert st == 200, st
    open(f"{OUT}/clip.mp4", "wb").write(mp4)

    results["clip"] = check_mp4(f"{OUT}/clip.mp4", end - clip_from, profile)
    ok &= results["clip"]["ok"]

    offsets = av_offsets(f"{OUT}/clip.mp4")
    results["av"] = {"flash_minus_beep_ms": offsets}
    if len(offsets) >= 3:
        results["av"]["spread_ms"] = round(max(offsets) - min(offsets), 1)
        results["av"]["median_offset_ms_info"] = round(float(np.median(offsets)), 1)
        ok &= max(offsets) - min(offsets) <= FRAME_MS
    else:
        ok = False

    jumps = tone_jumps(f"{OUT}/clip.mp4")
    bad = [(j, t, d) for j, t, d in jumps if j > 0.3 or d]
    near = {str(b): [(j, t) for j, t, d in jumps if abs(t - b) <= 0.5 and (j > 0.3 or d)] for b in joins}
    results["audio_joins"] = {
        "blocks_checked": len(jumps),
        "max_phase_jump_rad_within_500ms_of_each_join": {
            str(b): max([j for j, t, d in jumps if abs(t - b) <= 0.5], default=None) for b in joins},
        "discontinuities_near_joins": near,
        "discontinuities_whole_clip": bad[:20],
    }
    ok &= not any(near.values()) and all(
        v is not None for v in results["audio_joins"]["max_phase_jump_rad_within_500ms_of_each_join"].values())

    steps = box_steps(f"{OUT}/clip.mp4")
    values = [s for s, _ in steps]
    hist = {str(k): int(v) for k, v in zip(*np.unique(values, return_counts=True))}
    at_joins = {str(b): [s for s, t in steps if abs(t - b) <= 0.2] for b in joins}
    results["joins"] = {
        "joins_in_clip_s": joins,
        "steps_within_200ms_of_each_join": at_joins,
        "frame_steps_histogram_whole_clip": hist,
        "frames_checked": len(steps) + 1,
    }
    if CODEC == "h264":
        # An H.264 chunk starts on a keyframe, and the publisher's (OpenH264) come with the flashes
        # (scene cuts), after which it skips a frame or two: every join falls on a flash and such a
        # skip, so the box steps there say little. A copy can be checked exactly instead: around
        # each join, the clip's video packets must be the previous chunk's last 0.28 s and the next
        # chunk's first 0.28 s (window edges between frames), at the same times (none lost, none repeated).
        clip_pts = [t for t, _ in video_packets(f"{OUT}/clip.mp4")]
        keys = [t for t, k in video_packets(f"{OUT}/clip.mp4") if k]
        chunk_files = sorted(glob.glob(f"{OUT}/chunks/c-*.mkv"))
        checked = {}
        for b in joins:
            seq = next(j + 1 for j in range(len(durations) - 1)
                       if abs(sum(durations[:j + 1]) - clip_from - b) < 0.01)
            # `durations` follows the snapshot's entries, which follow the
            # sorted chunk files; the recorder's sequence numbers need not
            # start at 0.
            j = seq - 1
            if j + 1 >= len(chunk_files):
                # The next chunk is the open one, copied into the snapshot
                # from its .part file but not among the finished chunk files.
                continue
            prev = [t - durations[j] for t, _ in video_packets(chunk_files[j])]
            head = [t for t, _ in video_packets(chunk_files[j + 1]) if t < 0.28]
            want = [round(t, 3) for t in prev if t > -0.28] + [round(t, 3) for t in head]

            def packets_from(k):
                return [round(t - k, 3) for t in clip_pts if want[0] - 0.005 < t - k < 0.28]

            def same(got):
                return len(got) == len(want) and all(abs(x - y) <= 0.002 for x, y in zip(got, want))
            # The next chunk's first frame in the clip: a keyframe near the join. The copy's start
            # can be a frame or two off the asked-for time (both tracks alike), and the flashes
            # come as two keyframes 100 ms apart, so try each one within 100 ms.
            near = sorted((t for t in keys if abs(t - b) <= 0.1), key=lambda t: abs(t - b))
            k = next((t for t in near if same(packets_from(t))), None)
            checked[str(b)] = {"chunk": seq, "ok": k is not None}
            if k is None:
                checked[str(b)].update(keyframes_near=near, want=want,
                                       got=packets_from(near[0]) if near else None)
            else:
                checked[str(b)].update(chunk_start_offset_ms=round((k - b) * 1000, 1),
                                       packets_around_join=len(want))
        results["joins"]["h264_packets_at_joins"] = checked
        ok &= len(checked) >= 2 and all(c["ok"] for c in checked.values())
    else:
        ok &= len(joins) >= 2 and all(v and set(v) == {1} for v in at_joins.values())

    results["ok"] = bool(ok)
    print(json.dumps(results, indent=1, default=lambda o: o.item() if hasattr(o, "item") else str(o)))
    sys.exit(0 if ok else 1)


asyncio.run(main())
