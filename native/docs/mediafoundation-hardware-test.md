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

and it must print `test result: ok. 4 passed`. A machine without any H.264 MFT (an N edition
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
