# Running the Media Foundation encode test on real Windows hardware

`crates/semaphore-media-livekit/tests/mediafoundation.rs` encodes 300 frames in three simulcast
layers through the Media Foundation encoder factory and parses every slice header
(`tests/common/h264.rs`). The `windows-link` CI job runs it on a hosted runner, which has
Microsoft's software H.264 MFT and no GPU; that proves the software path and the event handling,
not a hardware encoder. Run it by hand after any change to the encoder
(`third_party/patches/webrtc-sys.patch`, `src/mediafoundation/*`).

What it needs: Windows 10 or 11 with the Media Feature Pack (every normal install; **N** editions
need it added), and for the hardware path a GPU whose driver registers a Media Foundation H.264
encoder MFT (NVIDIA NVENC, AMD AMF or Intel Quick Sync). Check with PowerShell before running:

```powershell
# The GPUs whose drivers register a hardware encoder MFT.
Get-CimInstance Win32_VideoController | Select-Object Name, DriverVersion
```

## On the runner (software MFT)

The CI step is:

```
cargo test --locked --release -p semaphore-media-livekit --test mediafoundation
```

and it must print `test result: ok. 7 passed`. A machine without any H.264 MFT (an N edition
without the Media Feature Pack) skips the encode test and says so; every other check still runs.

## On a real GPU

From the repo's `native/` folder, on the machine itself:

```
set SEMAPHORE_MF_HARDWARE_REQUIRED=1
cargo test --locked --release -p semaphore-media-livekit --test mediafoundation -- --nocapture
```

`SEMAPHORE_MF_HARDWARE_REQUIRED=1` turns "the probe used Microsoft's software encoder" into a
failure instead of a pass. A pass prints the MFT's friendly name, for example:

```
Media Foundation on NVIDIA H.264 Encoder MFT (hardware):
hardware NVIDIA H.264 Encoder MFT (asynchronous)
```

What a pass proves: an encoder MFT was activated only when the share started, the MFT negotiated
H.264 Constrained Baseline (`42e01f`) and NV12, three MFT instances encoded at once, every frame
came out once in order on every layer, the SPS/PPS preceded each requested IDR and no other IDR
appeared, and the stream is Annex B with POC/frame_num that wrap correctly past frame 256.

The probe's `hardware` flag is about the MFT selected for the 1280x720 probe. A hybrid laptop may
register several; if the encoder ends up on a different MFT than the one the probe chose, look at
`mediafoundation::state().report` (the test prints it with `--nocapture`).

## Logs from a real session

A packaged Windows build writes `%APPDATA%\semaphorechat\semaphore\data\logs\semaphore.log`
and `voice.log`. `voice.log` gets the encoder diagnostics at info **whatever `SEMAPHORE_LOG` is
set to** (development builds default to warn; the voice target bypasses that for these lines), so
a share can be explained from the files alone. The lines to read, in order:

- `encoder backend ...: listed/not listed (...)` and `encoder factory formats: ...`: what each
  backend saw when the `PeerConnectionFactory` was made, and the final codec list with its fmtp.
  Media Foundation lists every encoder MFT it found with the adapter it runs on and its LUID, so
  a hybrid machine shows which GPU's encoder will be tried first.
- `Media Foundation encodes H.264 with ...` or `Media Foundation: no H.264 encoder`: the
  share-start probe, with the MFT's name and whether it is hardware or software.
- `screen share: own_encoder=... needed=... pc_had_h264=... -> H264/Vp8`: the codec decision and
  its inputs.
- `screen share: source=... at ... fps ... layers=...`: what was captured and requested.
- `encoder H264: InitEncode ...`, `encoder H264: created ... (hardware|software)`, and
  `encoder H264: keyframe ... SPS yes PPS yes`: the encoder's lifecycle and keyframes.
- `Media Foundation: "<MFT>" on adapter "<adapter>" (LUID ...): <step>: <HRESULT>`: one GPU MFT
  failed setup (activation, its D3D11 device, `MFT_MESSAGE_SET_D3D_MANAGER`, its media types) and
  the encoder moved to the next MFT, ending with Microsoft's software one. The device is created
  on the adapter named here; a device on another GPU's adapter is refused with E_INVALIDARG.
- `Media Foundation: encoding with ...` / `encoding with the software MFT`: the MFT that is
  encoding, per simulcast layer.
- `screen share: the H.264 encoder failed and the share fell back to VP8 (libwebrtc: ...)`:
  libwebrtc gave up on H.264 and switched the sender to the VP8 backup, without renegotiating.
  The diagnostics just above say why.
- `screen share: requested H.264 but the sender is sending <codec>; replay will not work for this
  share`: the 10 s outbound line found the fallback after it happened, once per change.
- `encoder H264: 10s frames in=... out=... keyframes=... target_bps=... actual_kbps=...`: one
  line per layer per 10 s while sharing.

`SEMAPHORE_MF_FORCE_HW_FAIL=1` (test-only) makes the hardware path fail. The Windows CI test uses
it to prove that the software MFT keeps the share in H.264; don't set it for a real session.

## What only a real GPU can prove

- That a vendor MFT accepts the D3D11 device we create (`D3D11_CREATE_DEVICE_VIDEO_SUPPORT`) and
  the NV12 texture wrapped with `MFCreateDXGISurfaceBuffer`. The hosted runner never reaches that
  code because it selects the software MFT, which takes memory buffers.
- That the vendor's asynchronous event loop behaves as documented (one `METransformNeedInput`
  then one `METransformHaveOutput` per frame with low latency and no B frames).
- That the encoder honours `CODECAPI_AVEncMPVGOPSize = 0` (no periodic IDR) and
  `CODECAPI_AVEncVideoForceKeyFrame`, on that driver.
- That three simultaneous instances of the same hardware MFT fit the GPU's session limit (NVENC
  consumer cards allow several; some drivers allow fewer).
