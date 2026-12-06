"""Synthetic screen-share publisher for the replay passthrough spike.

Publishes a VP8 (or, with CODEC=h264, H.264) simulcast screen share (default 3440x1440@30, libwebrtc encoder, answers PLIs like a
real client) plus a screen-share audio track. Every FLASH_EVERY seconds the video shows white frames and
the audio plays a 1 kHz beep, both starting at the same capture instant: the clap/flash test. Under
the beeps the audio is a continuous TONE_HZ tone (phase from the sample count), so a gap or a repeat
anywhere in a recording shows as a phase jump, plus noise, so no stretch of the sound repeats.
Writes track sids to $PUB_JSON (default /out/pub.json). Joins room $ROOM as $IDENTITY.
"""
import asyncio, json, os, time
import numpy as np
from livekit import rtc, api

URL = os.environ.get("LK_URL", "ws://127.0.0.1:7880")
ROOM = os.environ.get("ROOM", "spike")
IDENTITY = os.environ.get("IDENTITY", "pub")
PUB_JSON = os.environ.get("PUB_JSON", "/out/pub.json")
W, H = int(os.environ.get("W", 3440)), int(os.environ.get("H", 1440))
FPS = 30
FLASH_EVERY = float(os.environ.get("FLASH_EVERY", 5))
FLASH_FRAMES = 3
SR = 48000
TONE_HZ = 440


def token():
    return (api.AccessToken(os.environ.get("LK_KEY", "devkey"),
                            os.environ.get("LK_SECRET", "secret-that-is-at-least-32-characters-long"))
            .with_identity(IDENTITY).with_grants(api.VideoGrants(room_join=True, room=ROOM))
            .to_jwt())


async def main():
    room = rtc.Room()
    await room.connect(URL, token())
    vsrc = rtc.VideoSource(W, H, is_screencast=os.environ.get("SCREENCAST", "1") == "1")
    asrc = rtc.AudioSource(SR, 1, queue_size_ms=100)
    vtrack = rtc.LocalVideoTrack.create_video_track("screen", vsrc)
    atrack = rtc.LocalAudioTrack.create_audio_track("screen-audio", asrc)
    bitrate = int(round(7.65 * (W * H * FPS) ** 0.75 / 1e5) * 1e5)  # publish.rs screen_share_bitrate
    vpub = await room.local_participant.publish_track(vtrack, rtc.TrackPublishOptions(
        source=rtc.TrackSource.SOURCE_SCREENSHARE, simulcast=True,
        video_codec=rtc.VideoCodec.H264 if os.environ.get("CODEC") == "h264" else rtc.VideoCodec.VP8,
        video_encoding=rtc.VideoEncoding(max_bitrate=bitrate, max_framerate=FPS),
        degradation_preference=rtc.DegradationPreference.BALANCED))  # publish.rs, 30 fps
    apub = await room.local_participant.publish_track(atrack, rtc.TrackPublishOptions(
        source=rtc.TrackSource.SOURCE_SCREENSHARE_AUDIO, dtx=False, red=True,
        audio_encoding={"max_bitrate": 128_000}))  # as the native client's share audio
    with open(PUB_JSON, "w") as f:
        json.dump({"video": vpub.sid, "audio": apub.sid, "w": W, "h": H, "bitrate": bitrate}, f)
    print("published", vpub.sid, apub.sid, bitrate, flush=True)

    # "Desktop": static blocky text-like noise, plus a moving window and a scrolling band.
    rng = np.random.default_rng(1)
    ysz, csz = W * H, (W // 2) * (H // 2)
    base_y = (rng.integers(0, 2, (H // 8, W // 8), dtype=np.uint8) * 150 + 40).repeat(8, 0).repeat(8, 1)
    white = np.concatenate([np.full(ysz, 235, np.uint8), np.full(2 * csz, 128, np.uint8)]).tobytes()
    chroma = np.full(2 * csz, 128, np.uint8)

    t0 = time.monotonic()

    async def video():
        n = 0
        while True:
            t = t0 + n / FPS
            await asyncio.sleep(max(0, t - time.monotonic()))
            ts = t - t0
            phase = ts % FLASH_EVERY
            if phase < FLASH_FRAMES / FPS - 1e-6:
                data = white
            else:
                y = base_y.copy()
                x = int((n * 12) % (W - 600))
                y[400:800, x:x + 600] = 200
                y[1000:1200] = np.roll(base_y[1000:1200], n * 8, axis=1)  # scrolling "text"
                data = np.concatenate([y.reshape(-1), chroma]).tobytes()
            vsrc.capture_frame(rtc.VideoFrame(W, H, rtc.VideoBufferType.I420, data),
                               timestamp_us=int(t * 1e6))
            n += 1

    async def audio():
        n = 0  # 10 ms frames
        spf = SR // 100
        k = np.arange(spf)
        while True:
            t = t0 + n / 100
            await asyncio.sleep(max(0, t - time.monotonic()))
            s0 = n * spf
            pos = (s0 / SR) % FLASH_EVERY
            # tone (continuity check) + noise (so the sound never repeats: chunk joins are found by it)
            buf = (900 * np.sin(2 * np.pi * TONE_HZ * (s0 + k) / SR)).astype(np.int16) + \
                rng.integers(-1000, 1000, spf).astype(np.int16)
            if pos < 0.1 - 1e-9:
                buf = buf + (12000 * np.sin(2 * np.pi * 1000 * (s0 + k) / SR)).astype(np.int16)
            fr = rtc.AudioFrame.create(SR, 1, spf)
            np.frombuffer(fr.data, dtype=np.int16)[:] = buf
            await asrc.capture_frame(fr)
            n += 1

    async def stats():
        while True:
            await asyncio.sleep(10)
            for st in await vtrack.get_stats():
                if st.WhichOneof("stats") == "outbound_rtp":
                    o = st.outbound_rtp
                    print("out", o.outbound.rid, f"{o.outbound.frame_width}x{o.outbound.frame_height}",
                          f"fps={o.outbound.frames_per_second:.1f}", f"kbps~{o.sent.bytes_sent*8/1000:.0f}tot",
                          "limit=", o.outbound.quality_limitation_reason, flush=True)

    await asyncio.gather(video(), audio(), stats())

asyncio.run(main())
