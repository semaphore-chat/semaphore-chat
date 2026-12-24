"""Analyze one end-to-end run (run.sh): join the chunks the recorder reported with a plain ffconcat,
then measure A/V against the publisher's flash/beep, frame and tone continuity across the joins, the
recorder's metrics, its CPU and memory, and whether other clients could see it. Prints JSON, with a
"verdict" against the pass criterion: A/V flat (spread within one frame), joins single-step, no tone
dips. The flash/beep offset itself is information: the recorder reproduces the sender's reports,
which is what viewers lip-sync by.

An H.264 run (pub.mjs) also checks the H.264 rules: keyframes at least every RECORDER_KEYFRAME_SECONDS
(10 s, plus the time the sender takes to answer), the top-layer gap left out of the file (no chunk at
the lower layer's size, the gap's frames missing rather than upscaled), and a new chunk at the new
size after the resize. Joins where the size changes, and the step across the gap, are reported apart
from the single-step check."""
import json, os, struct, subprocess, sys
import numpy as np

OUT = sys.argv[1]
PUB = json.load(open(f"{OUT}/pub.json"))
W, H = PUB.get("w", 3440), PUB.get("h", 1440)
CODEC = PUB.get("codec", "vp8")
KEYFRAME_MAX_S = 11.0  # the cadence (10 s) plus the sender's answer


def run(*a):
    return subprocess.run(list(a), capture_output=True, text=True)


def frames(path):
    out = run("ffprobe", "-v", "error", "-f", "lavfi", "-i", f"movie={path},signalstats",
              "-show_entries", "frame=pts_time:frame_tags=lavfi.signalstats.YAVG", "-of", "json").stdout
    return [(float(f["pts_time"]), float(f.get("tags", {}).get("lavfi.signalstats.YAVG", 0)))
            for f in json.loads(out)["frames"]]


def flashes(fr):
    on, prev = [], 0
    for pts, y in fr:
        if y > 200 and prev <= 200:
            on.append(pts)
        prev = y
    return on


def pcm(path):
    return np.frombuffer(subprocess.run(["ffmpeg", "-v", "error", "-i", path, "-map", "0:a:0", "-f", "s16le",
                                         "-ac", "1", "-ar", "48000", "-"], capture_output=True, check=True).stdout,
                         np.int16).astype(np.float64)


def start_time(path):
    return float(run("ffprobe", "-v", "error", "-select_streams", "a:0", "-show_entries", "stream=start_time",
                     "-of", "csv=p=0", path).stdout.strip() or 0)


def beeps(path, level=3000):
    x = pcm(path)
    s = start_time(path)
    loud = np.flatnonzero(np.abs(x) > level)
    on, last = [], -10**9
    for i in loud:
        if i - last > 48000 * 0.5:
            on.append(s + i / 48000)
        last = i
    return on


def tone_jumps(path, tone=440.0, block=960):
    x = pcm(path)
    n = len(x) // block * block
    t = np.arange(n) / 48000
    z = (x[:n] * np.exp(-2j * np.pi * tone * t)).reshape(-1, block).mean(axis=1)
    times = start_time(path) + (np.arange(len(z)) + 1) * block / 48000
    beep = beeps(path)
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


def box_steps(path, width_at):
    """Steps of the moving box between frames, in frames (1 = consecutive), with the pts of the later
    frame and the time since the earlier one. Frames are scaled to W x H for the search and the box's
    x mapped back to the frame's own width (width_at(pts)); a step across a width change is None."""
    proc = subprocess.Popen(["ffmpeg", "-v", "error", "-i", path, "-vf", f"scale={W}:{H}:flags=neighbor,crop={W}:40:0:580,format=gray",
                             "-fps_mode", "passthrough", "-f", "rawvideo", "-"], stdout=subprocess.PIPE)
    size = W * 40
    xs = []
    while True:
        buf = proc.stdout.read(size)
        if len(buf) < size:
            break
        f = np.frombuffer(buf, np.uint8).reshape(40, W)
        m = (np.abs(f.astype(int) - 214) < 10).mean(axis=0) > 0.7
        best, run_ = None, 0
        for i, v in enumerate(np.append(m, False)):
            if v:
                run_ += 1
            else:
                if run_ >= 400 and best is None:
                    best = i - run_
                run_ = 0
        xs.append(best)
    proc.wait()
    pts = [float(f["pts_time"]) for f in json.loads(run(
        "ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", "frame=pts_time", "-of", "json",
        path).stdout)["frames"]]
    steps = []
    for i, (a, b) in enumerate(zip(xs, xs[1:])):
        if a is None or b is None:
            continue
        wa, wb = width_at(pts[i]), width_at(pts[i + 1])
        step = None
        if wa == wb:
            step = round(((b - a) * wb / W % (wb - 600)) / 12)
        steps.append((step, pts[i + 1], pts[i + 1] - pts[i]))
    return steps


def codes(path, bits, block):
    """Each frame's draw index from the publisher's binary strip (pub.mjs), with its pts."""
    w = bits * block
    proc = subprocess.Popen(["ffmpeg", "-v", "error", "-i", path, "-vf", f"crop={w}:{block}:0:0,format=gray",
                             "-fps_mode", "passthrough", "-f", "rawvideo", "-"], stdout=subprocess.PIPE)
    ns = []
    while True:
        buf = proc.stdout.read(w * block)
        if len(buf) < w * block:
            break
        f = np.frombuffer(buf, np.uint8).reshape(block, w)[block // 4:-block // 4]
        n = 0
        for b in range(bits):
            if f[:, b * block + block // 4:(b + 1) * block - block // 4].mean() > 128:
                n |= 1 << b
        ns.append(n)
    proc.wait()
    pts = [float(f["pts_time"]) for f in json.loads(run(
        "ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", "frame=pts_time", "-of", "json",
        path).stdout)["frames"]]
    return list(zip(pts, ns))


res = {}
events = []
for entry_id, fields in json.load(open(f"{OUT}/events.json")):
    events.append(dict(zip(fields[::2], fields[1::2])) | {"id": entry_id})
res["events"] = [{k: e[k] for k in e if k not in ("id",)} for e in events if e["type"] != "chunk"]
chunks = sorted((e for e in events if e["type"] == "chunk"), key=lambda e: int(e["seq"]))
session_dir = None
man = []
for c in chunks:
    man.append({"file": c["file"], "start_s": float(c["startSeconds"]),
                "duration_s": float(c.get("durationSeconds", "nan")),
                "w": int(c["width"]), "h": int(c["height"]), "sync": c["sync"], "audio": c["hasAudio"],
                "codec": c.get("codec", "vp8"), "audio_codec": c.get("audioCodec"), "sps_hash": c.get("spsHash")})
rec_root = f"{OUT}/rec"
for root, _, files in os.walk(rec_root):
    if man and man[0]["file"] in files:
        session_dir = root
res["chunks"] = man
res["chunks_contiguous"] = all(abs(b["start_s"] - (a["start_s"] + a["duration_s"])) < 1e-5
                               for a, b in zip(man, man[1:]))
res["leftover_part_files"] = [f for _, _, fs in os.walk(rec_root) for f in fs if f.endswith(".part")]
with open(f"{OUT}/list.ffconcat", "w") as f:
    f.write("ffconcat version 1.0\n")
    for c in man:
        f.write(f"file '{session_dir}/{c['file']}'\nduration {c['duration_s']:.6f}\n")


def indexed(c):
    """The chunk's c-<seq>.idx lists every packet of the chunk, within the file."""
    path = f"{session_dir}/{c['file']}"
    idx_path = path.removesuffix(".mkv") + ".idx"
    if not os.path.exists(idx_path):
        return False
    with open(idx_path, "rb") as f:
        head, body = f.read(8), f.read()
    records = list(struct.iter_unpack("<QIIBBH", body[:len(body) // 20 * 20]))
    sizes = [int(p["size"]) for p in json.loads(run(
        "ffprobe", "-v", "error", "-show_entries", "packet=size", "-of", "json", path).stdout)["packets"]]
    return head == b"SRIDX\0\0\1" and len(body) % 20 == 0 and [r[1] for r in records] == sizes \
        and all(r[0] + r[1] <= os.path.getsize(path) for r in records)


res["unindexed_chunks"] = [c["file"] for c in man if not indexed(c)]
joined = f"{OUT}/joined.{'mkv' if CODEC == 'h264' else 'webm'}"
r = run("ffmpeg", "-v", "error", "-y", "-f", "concat", "-safe", "0", "-i", f"{OUT}/list.ffconcat",
        "-c", "copy", joined)
res["concat_stderr"] = r.stderr.strip()[-500:]
res["joined_probe"] = json.loads(run("ffprobe", "-v", "error", "-show_entries",
                                     "stream=codec_name,width,height,channels:format=duration", "-of", "json",
                                     joined).stdout)
dec = run("ffmpeg", "-v", "error", "-i", joined, "-f", "null", "-")
# (the null muxer's own complaint about frames closer than its time base isn't a decode error)
res["decode_errors"] = [l for l in dec.stderr.strip().splitlines() if "non monotonically increasing dts" not in l][:10]
joins = [c["start_s"] for c in man[1:]]
res["joins_s"] = joins

av = []
# pub.mjs's beep is at 12000; its noise (a 37 s loop) peaks past 3000 in places after two lossy codecs
a = beeps(joined, 6000 if CODEC == "h264" else 3000)
if CODEC == "h264":
    # Video time of each beep's draw index n0 = k * period: frame n0's, or the next frame's (the
    # sender may drop frames) less its time on the schedule
    scen = PUB["scenario"]
    fps, period = scen["FPS"], round(scen["beepEvery"] * scen["FPS"])
    coded = codes(joined, scen["codeBits"], scen["codeBlock"])
    v = []
    for k in range(1, max((n for _, n in coded), default=0) // period + 1):
        n0 = k * period
        after = [(n, p) for p, n in coded if n0 <= n <= n0 + 3]
        if after:
            n, p = min(after)
            v.append(p - (n - n0) / fps)
else:
    v = flashes(frames(joined))
for t in v:
    m = min(a, key=lambda x: abs(x - t), default=None)
    if m is not None and abs(m - t) < 2.5:
        av.append(round((t - m) * 1000, 1))
res["av_ms"] = av
if av:
    res["av_summary"] = {"min": min(av), "max": max(av), "spread": round(max(av) - min(av), 1),
                         "max_abs": max(abs(x) for x in av), "n": len(av)}



def width_at(t):
    w = man[0]["w"] if man else W
    for c in man:
        if t >= c["start_s"] - 0.001:
            w = c["w"]
    return w


if CODEC == "h264":
    # Steps between frames' draw indexes; a frame's time against its draw time (residual) shows a
    # join or the gap shifting the video in time
    steps = []
    for (pa, na), (pb, nb) in zip(coded, coded[1:]):
        steps.append((nb - na, pb, pb - pa))
    resid = [p - n / fps for p, n in coded]
    dres = [(round((rb - ra) * 1000, 1), pb) for (ra, rb, (pb, _)) in zip(resid, resid[1:], coded[1:])]
    res["residual_jump_ms"] = {
        "p50_abs": round(float(np.median([abs(d) for d, _ in dres])), 1),
        "p99_abs": round(float(np.percentile([abs(d) for d, _ in dres], 99)), 1),
        "at_joins": {str(j): [d for d, t in dres if abs(t - j) <= 0.05] for j in joins},
    }
else:
    steps = box_steps(joined, width_at)
# Frames missing on purpose (the top-layer gap): a step over a long hole, reported apart
holes = [(s, round(t, 3), round(dt, 3)) for s, t, dt in steps if dt > 0.25]
steps = [(s, t) for s, t, dt in steps if dt <= 0.25]
size_joins = [c["start_s"] for a, c in zip(man, man[1:]) if (a["w"], a["h"]) != (c["w"], c["h"])]
if CODEC == "h264":
    size_joins = []  # the draw index doesn't depend on the size
hist = {}
for s, _ in steps:
    hist[str(s)] = hist.get(str(s), 0) + 1
res["frame_steps_hist"] = hist
res["frame_steps_near_joins"] = {str(j): [s for s, t in steps if abs(t - j) <= 0.2] for j in joins if j not in size_joins}
res["frame_steps_not_1"] = [(s, round(t, 3)) for s, t in steps if s != 1][:20]
res["size_change_joins_s"] = size_joins
res["video_holes"] = holes

jumps = tone_jumps(joined)
res["tone"] = {
    "blocks": len(jumps),
    "max_jump_near_joins": {str(j): max([x for x, t, _ in jumps if abs(t - j) <= 0.5], default=None) for j in joins},
    "bad_near_joins": {str(j): [(x, t, d) for x, t, d in jumps if abs(t - j) <= 0.5 and (x > 0.3 or d)]
                       for j in joins},
    "bad_whole": [(x, t, d) for x, t, d in jumps if x > 0.3 or d][:20],
}

# Recorder log (slog JSON) and metrics
logs = [json.loads(l) for l in open(f"{OUT}/recorder.log") if l.startswith("{")]
res["subscribed"] = [{k: e.get(k) for k in ("kind", "mime", "fmtp", "clock")} for e in logs if e.get("msg") == "subscribed"]
res["log_warnings"] = [{k: e[k] for k in ("level", "msg") } | ({"err": e["err"]} if "err" in e else {})
                       for e in logs if e.get("level") in ("WARN", "ERROR")][:20]
metrics = {}
for l in open(f"{OUT}/metrics.txt"):
    if l.startswith("recorder_") and not l.startswith("#"):
        name, val = l.rsplit(" ", 1)
        metrics[name] = float(val)
res["metrics"] = {k: v for k, v in metrics.items() if "_bucket" not in k}
res["first_sr_after_subscribe_s"] = {
    k: round(metrics[f'recorder_first_sender_report_seconds_sum{{kind="{k}"}}'], 2)
    for k in ("video", "audio") if f'recorder_first_sender_report_seconds_sum{{kind="{k}"}}' in metrics}
res["sr_drift_le_ms"] = {}
for k in ("video", "audio"):
    count = metrics.get(f'recorder_sender_report_drift_seconds_count{{kind="{k}"}}', 0)
    within = {le: metrics.get(f'recorder_sender_report_drift_seconds_bucket{{kind="{k}",le="{le}"}}', 0)
              for le in ("0.001", "0.005", "0.02")}
    res["sr_drift_le_ms"][k] = {"reports": count} | {f"<={float(le)*1000:g}ms": n for le, n in within.items()}

# CPU and memory
rows = []
for l in open(f"{OUT}/cgroup.txt"):
    p = l.split()
    try:
        rows.append((float(p[0]), int(p[2]), int(p[4]), int(p[6]) if len(p) > 6 else None))
    except (IndexError, ValueError):
        pass
if len(rows) > 2:
    (t0, u0, _, _), (t1, u1, _, _) = rows[1], rows[-1]  # skip the start-up sample
    res["cpu_percent_of_one_core"] = round((u1 - u0) / 1e6 / (t1 - t0) * 100, 1)
    res["mem_mib"] = {"median": round(float(np.median([r[2] for r in rows])) / 2**20, 1),
                      "peak": round(max(r[3] or 0 for r in rows) / 2**20, 1)}

# Hidden participant: the server lists the recorder, no client sees it
obs = json.load(open(f"{OUT}/observer.json"))
rec_id = "replay-recorder-"
listed = [s for s in obs["samples"] if any(i.startswith(rec_id) for i in s["server"])]
res["hidden"] = {
    "samples": len(obs["samples"]),
    "samples_server_lists_recorder": len(listed),
    "samples_observer_sees_recorder": sum(any(i.startswith(rec_id) for i in s["visible"]) for s in obs["samples"]),
    "observer_join_events": obs["joined_events"],
    "observer_sees": sorted({i for s in obs["samples"] for i in s["visible"]}),
}

# H.264 rules
h264_ok = True
if CODEC == "h264":
    pk = json.loads(run("ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", "packet=pts_time,flags",
                        "-of", "json", joined).stdout)["packets"]
    keys = [float(p["pts_time"]) for p in pk if "K" in p.get("flags", "")]
    vid_pts = [float(p["pts_time"]) for p in pk]
    end = max(vid_pts) if vid_pts else 0
    # Keyframe intervals, not counting the holes (no frames there to be keyframes)
    ivs = []
    for a, b in zip(keys, keys[1:] + [end]):
        hole = sum(dt for _, t, dt in holes if a < t <= b)
        ivs.append(round(b - a - hole, 2))
    pub_log = open(f"{OUT}/pub.log").read() if os.path.exists(f"{OUT}/pub.log") else ""
    m = res["metrics"]
    res["h264"] = {
        "chunk_codecs": sorted({(c["codec"], c["audio_codec"]) for c in man}),
        "chunk_sizes": [(c["w"], c["h"]) for c in man],
        "keyframes": len(keys),
        "keyframe_interval_max_s": max(ivs, default=None),
        "keyframe_intervals_s": ivs,
        "keyframe_requests": {k.split('reason="')[1].rstrip('"}'): v for k, v in m.items()
                              if k.startswith("recorder_keyframe_requests_total")},
        "layer_gap_frames": m.get("recorder_layer_gap_frames_total"),
        "silent_audio_frames": m.get("recorder_silent_audio_frames_total"),
        "aac_encoder_starts": m.get("recorder_aac_encoder_starts_total"),
        "aac_encoder_failures": m.get("recorder_aac_encoder_failures_total"),
        "publisher_scenario": [l.split(" ", 1)[1][:200] for l in pub_log.splitlines()
                               if " gap " in l or " resized " in l or " published " in l],
    }
    scen = PUB.get("scenario", {})
    want_gap = scen.get("gapAt", 0) > 0
    want_resize = scen.get("resizeAt", 0) > 0
    small = [c for c in man if c["w"] < W * 0.9 and abs(c["w"] / c["h"] - W / H) < 0.02]
    checks = {
        "all_chunks_h264_aac": all(c["codec"] == "h264" and c["audio_codec"] == "aac" for c in man),
        "keyframe_cadence": bool(ivs) and max(ivs) <= KEYFRAME_MAX_S,
        "no_lower_layer_chunk": not small,
        "gap_left_out": (not want_gap) or (bool(holes) and (m.get("recorder_layer_gap_frames_total") or 0) > 0),
        "chunk_at_new_size": (not want_resize) or any((c["w"], c["h"]) == (scen["resizeW"], scen["resizeH"]) for c in man),
        "aac_encoder_ok": (m.get("recorder_aac_encoder_failures_total") or 0) == 0,
        # The top layer's return lands at its time: no jump in frame time against draw time
        "gap_in_time": all(abs(d) <= 1000 / fps for d, t in dres if any(abs(t - ht) < 0.001 for _, ht, _ in holes)),
    }
    res["h264"]["residual_jump_at_holes_ms"] = [d for d, t in dres if any(abs(t - ht) < 0.001 for _, ht, _ in holes)]
    res["h264"]["checks"] = checks
    h264_ok = all(checks.values())

av_ok = bool(av) and res["av_summary"]["spread"] <= 33.4
joins_ok = all(all(s == 1 for s in ss) for ss in res["frame_steps_near_joins"].values())
if CODEC == "h264":
    # The sender drops frames when its encoder falls behind, so a step of 2 at a join can be the
    # sender's; what the recorder must not do is shift the picture in time there: the frame time
    # against the draw time jumps at no join by more than a frame
    joins_ok = all(s >= 1 for ss in res["frame_steps_near_joins"].values() for s in ss) and \
        all(abs(d) <= 1000 / fps for ds in res["residual_jump_ms"]["at_joins"].values() for d in ds)
tone_ok = not any(res["tone"]["bad_near_joins"].values())
hidden_ok = res["hidden"]["samples_server_lists_recorder"] > 0 and res["hidden"]["samples_observer_sees_recorder"] == 0 \
    and not any(i.startswith(rec_id) for i in obs["joined_events"])
res["verdict"] = {"av_flat": av_ok, "joins_single_step": joins_ok, "no_tone_dips_at_joins": tone_ok,
                  "chunks_contiguous": res["chunks_contiguous"], "decodes_clean": not res["decode_errors"],
                  "recorder_hidden": hidden_ok, "h264_rules": h264_ok, "chunks_indexed": not res["unindexed_chunks"],
                  "pass": av_ok and joins_ok and tone_ok and res["chunks_contiguous"] and not res["decode_errors"]
                  and hidden_ok and h264_ok and not res["unindexed_chunks"]}
print(json.dumps(res, indent=1, default=lambda o: o.item()))  # numpy scalars
