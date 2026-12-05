"""One video TrackEgress start (see startrate.sh): prints `<ok|stuck> <seconds> <egress id>`."""
import asyncio, json, os, sys, time
from livekit import api

async def main():
    pub = json.load(open(os.environ["PUB_JSON"]))
    lk = api.LiveKitAPI("http://127.0.0.1:7880", os.environ["LK_KEY"], os.environ["LK_SECRET"])
    t0 = time.time()
    e = await lk.egress.start_track_egress(api.TrackEgressRequest(
        room_name=os.environ["ROOM"], track_id=pub["video"],
        file=api.DirectFileOutput(filepath=f"/out/trial/{int(t0 * 1000)}.webm")))
    result = "stuck"
    while time.time() - t0 < float(os.environ.get("WAIT", 12)):
        r = (await lk.egress.list_egress(api.ListEgressRequest(egress_id=e.egress_id))).items[0]
        if r.status == api.EgressStatus.EGRESS_ACTIVE:
            result = "ok"
            break
        if r.status not in (api.EgressStatus.EGRESS_STARTING,):
            result = f"status{r.status}"
            break
        await asyncio.sleep(0.1)
    print(result, round(time.time() - t0, 2), e.egress_id, flush=True)
    await lk.egress.stop_egress(api.StopEgressRequest(egress_id=e.egress_id))
    await lk.aclose()

asyncio.run(main())
