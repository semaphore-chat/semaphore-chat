"""A second client in the room: records which participants it can see, and
which the server lists, every second for $SECONDS. The recorder joins as a
hidden participant, so the server lists it but no client may see it.
Writes $OUT_JSON."""
import asyncio, json, os, time
from livekit import rtc, api

URL = os.environ.get("LK_URL", "ws://127.0.0.1:7880")
HTTP_URL = URL.replace("ws://", "http://").replace("wss://", "https://")
ROOM = os.environ.get("ROOM", "e2e")
KEY, SECRET = os.environ["LK_KEY"], os.environ["LK_SECRET"]


async def main():
    tok = (api.AccessToken(KEY, SECRET).with_identity("observer")
           .with_grants(api.VideoGrants(room_join=True, room=ROOM, can_publish=False)).to_jwt())
    room = rtc.Room()
    joined = []
    room.on("participant_connected", lambda p: joined.append(p.identity))
    await room.connect(URL, tok, rtc.RoomOptions(auto_subscribe=False))
    lk = api.LiveKitAPI(HTTP_URL, KEY, SECRET)
    samples = []
    end = time.monotonic() + float(os.environ.get("SECONDS", 30))
    while time.monotonic() < end:
        listed = await lk.room.list_participants(api.ListParticipantsRequest(room=ROOM))
        samples.append({"t": time.time(),
                        "visible": sorted(p.identity for p in room.remote_participants.values()),
                        "server": sorted(p.identity for p in listed.participants)})
        await asyncio.sleep(1)
    await lk.aclose()
    await room.disconnect()
    with open(os.environ.get("OUT_JSON", "/out/observer.json"), "w") as f:
        json.dump({"joined_events": joined, "samples": samples}, f)

asyncio.run(main())
