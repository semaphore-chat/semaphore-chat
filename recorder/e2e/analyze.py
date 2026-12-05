"""Analyze one end-to-end run (run.sh): join the chunks the recorder reported with a plain ffconcat,
then measure A/V against the publisher's flash/beep, frame and tone continuity across the joins, the
recorder's metrics, its CPU and memory, and whether other clients could see it. Prints JSON, with a
"verdict" against the pass criterion: A/V flat (spread within one frame), joins single-step, no tone
dips. The flash/beep offset itself is information: the recorder reproduces the sender's reports,
which is what viewers lip-sync by."""
import json, os, subprocess, sys
import numpy as np

OUT = sys.argv[1]
W = 3440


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


def beeps(path):
    x = pcm(path)
    s = start_time(path)
    loud = np.flatnonzero(np.abs(x) > 3000)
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


def box_steps(path):
    proc = subprocess.Popen(["ffmpeg", "-v", "error", "-i", path, "-vf", f"scale={W}:1440:flags=neighbor,crop={W}:40:0:580,format=gray",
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
        steps.append((round(((b - a) % 2840) / 12), pts[i + 1]))
    return steps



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
                "w": int(c["width"]), "h": int(c["height"]), "sync": c["sync"], "audio": c["hasAudio"]})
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
r = run("ffmpeg", "-v", "error", "-y", "-f", "concat", "-safe", "0", "-i", f"{OUT}/list.ffconcat",
        "-c", "copy", f"{OUT}/joined.webm")
res["concat_stderr"] = r.stderr.strip()[-500:]
joined = f"{OUT}/joined.webm"
res["joined_probe"] = json.loads(run("ffprobe", "-v", "error", "-show_entries",
                                     "stream=codec_name,width,height,channels:format=duration", "-of", "json",
                                     joined).stdout)
dec = run("ffmpeg", "-v", "error", "-i", joined, "-f", "null", "-")
res["decode_errors"] = dec.stderr.strip().splitlines()[:10]
joins = [c["start_s"] for c in man[1:]]
res["joins_s"] = joins

av = []
v, a = flashes(frames(joined)), beeps(joined)
for t in v:
    m = min(a, key=lambda x: abs(x - t), default=None)
    if m is not None and abs(m - t) < 2.5:
        av.append(round((t - m) * 1000, 1))
res["av_ms"] = av
if av:
    res["av_summary"] = {"min": min(av), "max": max(av), "spread": round(max(av) - min(av), 1),
                         "max_abs": max(abs(x) for x in av), "n": len(av)}

steps = box_steps(joined)
hist = {}
for s, _ in steps:
    hist[str(s)] = hist.get(str(s), 0) + 1
res["frame_steps_hist"] = hist
res["frame_steps_near_joins"] = {str(j): [s for s, t in steps if abs(t - j) <= 0.2] for j in joins}
res["frame_steps_not_1"] = [(s, round(t, 3)) for s, t in steps if s != 1][:20]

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

av_ok = bool(av) and res["av_summary"]["spread"] <= 33.4
joins_ok = all(all(s == 1 for s in ss) for ss in res["frame_steps_near_joins"].values())
tone_ok = not any(res["tone"]["bad_near_joins"].values())
hidden_ok = res["hidden"]["samples_server_lists_recorder"] > 0 and res["hidden"]["samples_observer_sees_recorder"] == 0 \
    and not any(i.startswith(rec_id) for i in obs["joined_events"])
res["verdict"] = {"av_flat": av_ok, "joins_single_step": joins_ok, "no_tone_dips_at_joins": tone_ok,
                  "chunks_contiguous": res["chunks_contiguous"], "decodes_clean": not res["decode_errors"],
                  "recorder_hidden": hidden_ok,
                  "pass": av_ok and joins_ok and tone_ok and res["chunks_contiguous"] and not res["decode_errors"] and hidden_ok}
print(json.dumps(res, indent=1, default=lambda o: o.item()))  # numpy scalars
