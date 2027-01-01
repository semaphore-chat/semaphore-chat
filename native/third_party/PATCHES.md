# Our patches to `webrtc-sys` 0.3.53, `libwebrtc` 0.4.0, `livekit` 0.10.1 and `gpui-base` 0.9.0

Both are LiveKit's crates (Apache-2.0), vendored from crates.io through `series` and `vendor.sh`
like the GPUI crates (see [README.md](README.md)). The patches add only what screen and camera
publishing need and the crates don't expose, drop the software encoders we never use, and keep
ICE off container and VM interfaces. The prebuilt libwebrtc that `webrtc-sys` downloads
already contains all of it: everything here is glue compiled by `webrtc-sys`'s own build script
against the prebuilt's headers, so no libwebrtc rebuild is involved.

Every change to `webrtc-sys` and `libwebrtc` is marked `Semaphore patch` in the source.

## `patches/webrtc-sys.patch`

| File | Change | Why |
|---|---|---|
| `src/desktop_capturer.rs`, `src/desktop_capturer.cpp` | `DesktopCapturerOptions` gains `allow_wgc`, `target_width`, `target_height` | `allow_wgc = false` gives screens DXGI or GDI and windows GDI on Windows: no yellow capture border, for picker thumbnails. The target size goes to `DesktopCaptureOptions::set_width/height`, so on PipeWire the compositor scales instead of us. Upstream always turned WGC on |
| `include/livekit/desktop_capturer.h`, `src/desktop_capturer.rs` | `DesktopCapturer::set_max_frame_rate` | Calls `webrtc::DesktopCapturer::SetMaxFrameRate`. PipeWire negotiates it with the compositor; without it libwebrtc copies every buffer at the monitor's refresh rate (144 a second on a 144 Hz screen) whatever rate we pull frames at. Other capturers ignore it |
| `include/livekit/camera_capturer.h`, `src/camera_capturer.cpp`, `src/camera_capturer.rs` (new) | A cxx bridge over `webrtc::VideoCaptureModule` and `VideoCaptureFactory`: open a backend, list devices with their modes, start a mode into a `NativeVideoSink`, stop | Cameras. libwebrtc has PipeWire and V4L2 camera backends on Linux and DirectShow on Windows, but `webrtc-sys` binds none of them. Frames reuse the existing `NativeVideoSink`, the one remote tracks use, so they arrive in Rust as ordinary `VideoFrame`s with no copy |
| `build.rs` | Builds the camera bridge on Linux and Windows; links `oleaut32` on Windows | macOS cameras live in the ObjC SDK, not in `VideoCaptureModule`, so it's left out there. DirectShow returns device names as VARIANTs |
| `src/lib.rs` | `pub mod camera_capturer` on Linux and Windows | |
| `src/video_encoder_factory.cpp` | The software encoder template lists VP8 only (upstream: VP8, OpenH264, libaom AV1, VP9). The software backend (`Factory`) is now a small class: that template plus the runtime OpenH264 below, which lists H264 only while a library is loaded. Exact duplicate formats are dropped from `GetSupportedFormats` (VideoToolbox or NVENC and OpenH264 can list the same H264). `VideoEncoderFactory::Create` gives the `SimulcastEncoderAdapter` a software fallback factory (OpenH264) when a hardware backend encodes the H264 (`UsesHardwareEncoder`); upstream passes none. The hardware factories are probed only when asked (see the VA-API and NVENC rows). Automatic backend choice skips a backend whose `Create` returns null (VA-API listed from files, then its probe failed) and tries the next, the software factory last | Size: the linker keeps an encoder only if the template names it, so this drops libaom and OpenH264, 3.8 MB of the app ([docs/size.md](../docs/size.md)). It also keeps the OpenH264 compiled into the prebuilt libwebrtc out of the app: only Cisco's own binary, downloaded separately, carries Cisco's patent licence, so that copy must never be linked (`scripts/check-no-static-openh264.sh` checks the release binaries). The fallback lets a layer whose hardware encoder won't start (a GPU's session limit, a driver error) carry on in software instead of failing the track |
| `src/openh264/` (new), `src/openh264.rs`, `src/openh264.cpp`, `include/livekit/openh264.h` (new) | `openh264_load(path)` / `openh264_version()`: opens Cisco's OpenH264 library by full path (`dlopen` with `RTLD_LOCAL`, or `LoadLibraryExW`), resolves `WelsCreateSVCEncoder`, `WelsDestroySVCEncoder` and `WelsGetCodecVersionEx` by name, and refuses another major.minor than the headers in `src/openh264/wels/` (Cisco's 2.7.0 API headers, BSD-2, with their LICENSE). `OpenH264EncoderFactory` and its encoder: H264 Constrained Baseline (`42e01f`, packetization-mode 1) adapted from libwebrtc's `h264_encoder_impl.cc`, one stream per instance (the simulcast adapter splits layers), no periodic keyframes (`uiIntraPeriod` 0: an IDR on the first frame, on a layer resuming and on request), SPS/PPS id constant, screen-content mode only for screen-share content, `constraint_set1` set on its SPS | H.264 screen shares, so replay clips can be copied rather than transcoded, on machines without a hardware encoder. Cisco's terms cover only its binary when it is downloaded separately and the user can turn it off, so the app loads it at runtime and never bundles it; the app checks the file's pinned SHA-256 first (`semaphore-media-livekit/src/openh264.rs`, `openh264.pin`) |
| `src/video_encoder_probe.rs`, `src/video_encoder_probe.cpp`, `include/livekit/video_encoder_probe.h` (new) | `encode_probe`: encodes synthetic frames through a `VideoEncoderFactory` (backend choice, simulcast adapter, fallback) with given layers and keyframe requests, and returns each encoded frame. `profile_level_id` sets the negotiated format's level, which the factory would otherwise advertise as 3.1 | Tests check the bitstream (profile, frame types, keyframes on request, each layer's size) without a peer connection: `semaphore-media-livekit/tests/openh264_smoke.rs`; the NVENC test uses it to encode at a negotiated level of 5.1 |
| `include/livekit/h264_level.h` (new), `include/livekit/webrtc.h`, `src/webrtc.cpp`, `src/webrtc.rs`; libwebrtc `src/native/h264_level.rs` (new), `src/native/mod.rs`, `src/lib.rs` | `h264_required_level_idc` / `h264_encoder_level_idc`: the lowest H.264 level whose ITU-T Table A-1 MaxFS, MaxMBPS and MaxBR limits cover a layer's width, height, frame rate and bitrate, and max(negotiated, required) capped at 6.2 (6.2 for the shared helper; OpenH264 caps at the 5.2 its `ELevelIdc` stops at), recording `encoder H264: level raised from 5.1 to 5.2 for 3440x1440@60`. NVENC, VA-API, Media Foundation and OpenH264 select their level with it, per simulcast layer | 3440x1440 at 60 fps is 215x90 macroblocks, 1,161,000 MB/s against level 5.1's 983,040: NVENC refused `InitEncode` under a negotiated level 5.1 (`NV_ENC_ERR_INVALID_PARAM`, error 8) and the share switched to VP8. VA-API wrote 4.1 in every SPS, and Media Foundation and OpenH264 left the level to the MFT/OpenH264 |
| `build.rs`, `src/lib.rs` | Builds and exports the OpenH264 and probe bridges above; reruns on `src/**/*.h` | |
| `src/mediafoundation/*` (new), `src/mediafoundation.rs`, `src/mediafoundation.cpp`, `include/livekit/mediafoundation.h` (new), `build.rs`, `src/video_encoder_factory.cpp` (`AddMediaFoundationFactory`), `src/lib.rs`; libwebrtc `src/native/mediafoundation.rs`, `src/native/mod.rs` | The Windows H.264 encoder on Media Foundation: one `IMFTransform` per simulcast layer, NV12 in (libyuv), Annex B H.264 Constrained Baseline (`42e01f`, packetization-mode 1) out. `MFTEnumEx` picks a hardware MFT (NVENC, AMF, Quick Sync; asynchronous, `MF_TRANSFORM_ASYNC_UNLOCK`) or Microsoft's software MFT, checked from the registry only until an encoder is created or a share starts. Low latency, no B frames, GOP 0 (keyframes on request via `CODECAPI_AVEncVideoForceKeyFrame`), CBR with `SetRates` mapped to `CODECAPI_AVEncCommonMeanBitRate` and the output frame rate; SPS/PPS cached and repeated before an IDR that lacks them, and a Baseline SPS gains constraint_set1. The share-start probe activates the MFT, makes a D3D11 device for a hardware one and negotiates the types; a failure reports no encoder, so `openh264::needed` turns true and the share falls back as VA-API does. Links `mfplat`, `mfuuid`, `mf`, `strmiids`, `ole32` | Hardware H.264 on Windows, so high-resolution shares no longer drop frames and Windows does not need Cisco's OpenH264 download (except N editions without the Media Feature Pack). `semaphore-media-livekit/tests/mediafoundation.rs` |
| `build.rs`, `src/vaapi/*`, `src/vaapi.rs`, `src/vaapi.cpp`, `include/livekit/vaapi.h`, `src/video_encoder_factory.cpp` (`AddVaapiFactory`); libwebrtc `src/native/vaapi.rs` | The VA-API H.264 encoder is built on x86 Linux as upstream (libva headers via `pkg-config`, libva and libva-drm dlopened through the implib stubs, never NEEDED), but nothing opens a VA display until `ProbeVaapi` runs: the app calls it (`vaapi::probe`) when a screen share starts, once per process. Before that the factory lists H.264 only if files say it likely works (`VaapiLikely`: a `/sys/class/drm/renderD*/device/driver` of i915, xe, amdgpu or radeon, and that driver's `*_drv_video.so` in `LIBVA_DRIVERS_PATH` or the usual folders; nothing is loaded or opened); after it, only if the probe found an encoder. `AddVaapiFactory` no longer probes when the factory is made (call start). The probe enumerates every `/dev/dri/renderD*` (upstream: renderD128 and 129 only), asks each node's DRM driver name with `DRM_IOCTL_VERSION`, and skips `nvidia-drm` before `vaGetDisplayDRM`/`vaInitialize`, as well as a node whose VA drivers don't include a set `LIBVA_DRIVER_NAME` (a hybrid laptop with `LIBVA_DRIVER_NAME=nvidia` would otherwise load NVIDIA's VA driver on the Intel node; the file-only guess says no for such a node too); it needs H.264 Constrained Baseline encode (EncSlice or EncSliceLP). `Create` probes too (cached) and returns no encoder if the probe found none. The encoder: keyframes only on request (upstream: an IDR every 5 s), CAVLC for Constrained Baseline (upstream sent CABAC under a Baseline SPS), `MaxFrameNum`/`MaxPicOrderCntLsb` equal to the SPS field widths (upstream: twice them, which periodic IDRs hid), the slice header's `pic_order_cnt_lsb` written as the lsb (upstream wrote the whole POC into the 8-bit field, and the unmasked bit writer ORed its bit 8 into `frame_num` from frame 256 after an IDR on; `bitstream_put_ui` now masks every value to its field), and `calc_poc`'s state per encoder instead of function statics shared by every encoder (a simulcast share runs one per layer) | Upstream probed when every call started: `vaInitialize` on an NVIDIA render node loads NVIDIA's VA driver, which builds a CUDA context (386 MiB of VRAM, about 180 MB of RSS during the check, then about 100 MB of RSS and a CUDA thread for the rest of the process), and it only decodes. A peer connection offers only the formats the factory listed when it was made (`CodecVendor` keeps them), so the factory must answer at call start without probing: hence the file-only guess, and the probe at share start makes the publish-time choice exact. The encoder fixes make the stream what the SDP promises (Constrained Baseline) and keep a long share decodable (picture order wraps correctly; keyframes cost bitrate only when a viewer asks) The probe also reads the driver's `VAConfigAttribMaxPictureWidth`/`MaxPictureHeight` (`VaapiProbe::max_width`/`max_height`), so the app caps an H.264 screen share's top layer to a frame the encoder takes. |
| `build.rs`, `src/nvenc.rs`, `src/nvenc.cpp`, `include/livekit/nvenc.h` (new), `src/nvidia/nvenc_probe.h`, `src/nvidia/nvenc_probe.cpp` (new), `src/nvidia/nvidia_encoder_factory.*`, `src/nvidia/nvidia_decoder_factory.*`, `src/nvidia/h264_encoder_impl.cpp`, `src/nvidia/h264_decoder_impl.cpp`, `src/nvidia/h265_decoder_impl.cpp`, `src/video_encoder_factory.cpp` (`AddNvencFactory`), `src/video_decoder_factory.cpp`, `include/livekit/video_decoder_factory.h`, `src/video_decoder_probe.rs` (new), `src/video_decoder_probe.cpp` (new), `include/livekit/video_decoder_probe.h` (new); libwebrtc `src/native/nvenc.rs` (new), `src/native/video_decoder_probe.rs` (new), `src/native/mod.rs`, `src/lib.rs` | The NVENC H.264 encoder is compiled whenever CUDA's headers are (the build images install `cuda_cudart`'s `include/`), but nothing initialises CUDA until `ProbeNvenc` runs: the app calls `nvenc::probe` when a screen share starts, once per process. Before that the factory answers from files alone (`NvencLikely`: `/proc/driver/nvidia/version` and `libcuda.so.1`/`libnvidia-encode.so.1` on the loader path, nothing loaded); after it, only if the GPU opened an H.264 encode session with NV12 input. The probe's temporary CUDA context is destroyed before it returns. `NvidiaVideoEncoderFactory` no longer holds the process-wide `CudaContext`: each encoder (one per simulcast layer) takes a reference and releases it when destroyed, so the context goes when the last encoder does. `NvidiaH264EncoderImpl` sets `NV_ENC_H264_PROFILE_BASELINE_GUID` (upstream left it zeroed, so NVENC autoselected High and the bitstream didn't match the SDP's 42e01f). The decoder factory no longer initialises CUDA when it is built (call start) either: `IsSupported` checks files and `Create` makes the context. Each NVDEC decoder takes its own `CudaContext` reference and releases it when destroyed, so the context goes when the last NVENC encoder or NVDEC decoder does. NVDEC's H264 decoder is wrapped in `webrtc::CreateVideoDecoderSoftwareFallbackWrapper`: WebRTC gives a factory-made decoder no fallback of its own, so the livekit factory wraps it where the internal software H264 decoder is known to work; a null `Create` decodes H264 in software directly, a failed `Configure` falls back, and `NvDecoder` errors from `Decode` (it throws, hence the catch in both decoder impls) return `WEBRTC_VIDEO_CODEC_FALLBACK_SOFTWARE` for H264. H265 has no software decoder and reports an error. `video_decoder_probe` decodes frames through the real factory, so `semaphore-media-livekit/tests/nvdec.rs` checks NVDEC decodes 300 NVENC frames at their size and that no CUDA context outlives the decoders and encoders. The probe also returns the GPU's `NV_ENC_CAPS_WIDTH_MAX`/`HEIGHT_MAX` (`NvencProbe::max_width`/`max_height`), so the app caps an H.264 screen share's top layer to a frame the encoder takes. |
| `src/peer_connection.cpp` | `~PeerConnection` closes the connection | A call that ends while it is still connecting can no longer crash the app. `semaphore-media-livekit/tests/peer_connection_drop.rs` fails without it. Drop this once upstream closes there itself |
| `src/audio_track.cpp`, `src/webrtc.cpp`, `include/livekit/desktop_capturer.h` | A call's audio and screen capture stop in a fixed order when it ends | A call's audio and screen capture stop in a fixed order when it ends. `semaphore-media-livekit/tests/audio_source_drop.rs` covers the audio source. Drop this once upstream does the same |
| `include/livekit/network_filter.h`, `src/network_filter.cpp`, `src/network_filter.rs` (new), `src/peer_connection_factory.cpp`, `build.rs`, `src/lib.rs` | Desktop Linux only. The factory gets a `FilteredNetworkManager`: libwebrtc's `BasicNetworkManager` without `docker<n>`, `docker_gwbridge`, `veth*`, `virbr<n>` (and `-nic`), `br-<12 hex>`, `podman<n>`, `cni-podman<n>`, `cni<n>`, `lxcbr<n>` and `lxdbr<n>`. A network holding the default route's address is always kept, so an uplink with such a name survives next to a VPN. Loopback, VPN and other bridges (`br0`, `br-lan`) are as before. If only loopback would be left, nothing is filtered. That also applies mid-call: if the real network drops while containers run, ICE can gather on their bridges and may keep switching routes after it returns, until an ICE restart. A Docker bridge with a custom name (`com.docker.network.bridge.name`) can't be told by name and is still offered. `keep_interfaces` exposes the name rule to Rust for tests | We gave the factory no network manager, so libwebrtc's default listed every interface and ICE kept switching between pairs on Docker's addresses ([#1200](https://github.com/semaphore-chat/semaphore-chat/issues/1200)). Its `network_ignore_mask` filters by adapter type and its ignore list takes exact names; `veth` and `br-` names are random. `semaphore-media-livekit/tests/network_filter.rs` checks the rule; `proof/test-ice-interfaces.sh` checks the factory uses it, on interfaces made up in a container with no network (CI runs it, so a `webrtc-sys` bump that drops the factory line fails there) |
| `src/encoder_tap.rs` (new), `src/video_encoder_factory.cpp` (`VideoEncoderWrapper`), `src/rtp_sender.*`, `include/livekit/rtp_sender.h`, `build.rs`, `src/lib.rs`, `src/video_encoder_probe.*` | A tap on a tagged encoder's output, for local replays: the wrapper copies the **largest** layer's encoded frames (bytes, capture time on `webrtc::TimeMicros`, keyframe flag, size, codec) into a bounded channel, and asks that layer for a keyframe when a sink attaches and every 4 s after, and again after 1 s, then 2 s, while the sink waits for one that has not come. For H264 the keyframe flag is read from the bytes (an IDR), whatever the encoder says; a sink starts, and resumes after a gap, only at such a frame. The sender's encoder selector puts the tag (`x-semaphore-encoder-tap`) on the video format, with or without a backend choice; the factory strips it before any backend sees it, and it never reaches the SDP. The tag is only read from our own selector: `set_remote_description` (`src/peer_connection.cpp`) strips it from the other side's description, and tap ids are random 64-bit numbers. A share's first frames can be missed, since libwebrtc makes an untagged encoder before the selector replaces it (changing that would change negotiation). `encoder_tap::now_micros` reads the same `webrtc::TimeMicros`, so sound kept next to the video is stamped on its clock (`video_encoder_factory.*`). `encode_probe_tapped` runs it with layers switched off. The layer is picked by its configured size, not its index: livekit's SDK orders simulcast streams high to low. The encoder thread only copies and `try_send`s: a full queue drops frames up to the next keyframe (`after_gap`) | The recorder keeps what is already being sent, without a second encode. `tests/encoder_tap.rs` in `semaphore-media-livekit` covers it |

## `patches/libwebrtc.patch`

| File | Change | Why |
|---|---|---|
| `src/desktop_capturer.rs`, `src/native/desktop_capturer.rs` | `DesktopCapturerOptions::set_allow_wgc`, `set_target_size`; `DesktopCapturer::set_max_frame_rate` | The safe API over the `webrtc-sys` additions above |
| `src/native/openh264.rs`, `src/native/video_encoder_probe.rs` (new), `src/native/mod.rs`, `src/lib.rs` | `libwebrtc::native::openh264::{load, version}` and `libwebrtc::native::video_encoder_probe::encode` | The safe API over the OpenH264 and probe bridges above |
| `src/native/mediafoundation.rs` (new), `src/native/mod.rs`, `src/lib.rs` | `libwebrtc::native::mediafoundation`: `compiled_in`, `available`, `encoder`, `probe`, `state`, `probe_pending`, `activation_count` | The safe API over the `webrtc-sys` Media Foundation bridge above; `activation_count` is what the test uses to prove factory creation activates no MFT |
| `src/native/camera_capturer.rs` (new), `src/native/mod.rs`, `src/lib.rs` | `libwebrtc::native::camera_capturer`: `CameraCapturer::new(CameraBackend, timeout)`, `devices()`, `start(id, mode, on_frame)`, `stop()` | The safe API over the camera bridge. `CameraBackend::PipeWire { fd }` takes an fd that libwebrtc then owns (it passes it to `pw_context_connect_fd`); `None` asks the xdg camera portal, which a sandbox needs |
| `src/desktop_capturer.rs` | `DesktopCapturer::select_source_id` | "Same as last time" in the share dialog ([#1034](https://github.com/semaphore-chat/semaphore-chat/issues/1034)). libwebrtc files the ScreenCast portal's restore token under a source id, sends it when a capturer starts with that id selected, and never replaces a filed one (`RestoreTokenManager::AddToken` inserts), so a restored share would keep the used token. Upstream selects a source only inside `start_capture`; selecting the capturer's own id just after it files the new token there instead. Whether the answer had a token is read from the portal's D-Bus signal in our own crate (`semaphore-media-livekit/src/video/portal_bus.rs`), because libwebrtc files the token it sent when the portal returns none |
| `src/native/encoder_tap.rs` (new), `src/native/mod.rs`, `src/lib.rs`, `src/rtp_sender.rs`, `src/native/rtp_sender.rs`, `src/native/video_encoder_probe.rs` | `libwebrtc::native::encoder_tap::{EncoderTap, EncodedFrame, now_micros}`, `RtpSender::set_video_encoder_tap`, `video_encoder_probe::encode_tapped` | The safe API over the `webrtc-sys` tap above |

## `patches/livekit.patch`

Two parts. **A backport of upstream's fix in `livekit` 0.11.0, which goes when `livekit` is bumped
to 0.11 or later: [#1092](https://github.com/semaphore-chat/semaphore-chat/issues/1092).** It is
upstream's code, not ours, so it carries no `Semaphore patch` markers. And our backup-codec support
(below), which is marked and gets rebased at that bump.

| File | Change | Why |
|---|---|---|
| `src/room/mod.rs` | 0.11.0's `RoomSession::release_remote_participants`, called first in `close` before anything can suspend, and the `closing` flag it sets under the participant map's write lock; `create_participant` returns `None` once it's set, and its two callers skip such a participant | Each remote publication's handlers hold its participant and the participant holds the publication, so closing a room with anyone else still in it leaked both. The participant holds the RTC engine and that holds `LkRuntime`, so the `PeerConnectionFactory`, its threads (`signaling_thread`, `network_thread`, `SyntheticAudioDevice`) and their memory outlived every call. Releasing first also covers a close that is cancelled or hangs (a lost room's background close) |
| `src/room/participant/remote_participant.rs`, `src/room/participant/mod.rs` | 0.11.0's files verbatim: `RemoteParticipant::teardown` (unregisters each publication's callbacks, silently) and the `closed` flag that rejects updates and pending `add_subscribed_media_track` calls after it; publications are added and removed only under that flag's lock, so `Participant` no longer dispatches `add_publication`/`remove_publication` | The other half of the same fix |
| `src/room/options.rs`, `src/rtc_engine/rtc_session.rs`, `src/room/participant/local_participant.rs` | `TrackPublishOptions::encoder_tap`: marks a screen share's primary sender for the encoder tap. Ignored for other sources and never applied to a backup codec's sender. Re-exports `EncoderTap` and `EncodedFrame` | The camera and the VP8 backup must never be recorded |
| `src/room/track/local_video_track.rs` | `LocalVideoTrack::set_keep_top_layer`: the primary sender's highest layer stays active whatever dynacast asks, also in `refresh_publishing_layers` (renegotiation, reconnect). Screen shares only. Off by default. The dynacast qualities lock is held while they are applied, so the two can't interleave | With nobody watching, dynacast switches every layer off and the tap would get nothing |

### A negotiation request is never left behind

Marked `Semaphore patch`. Drop it when `livekit` has upstream's
[#1777](https://github.com/livekit/rust-sdks/pull/1777).

| File | Change | Why |
|---|---|---|
| `src/rtc_engine/rtc_session.rs` | `publisher_negotiation_needed` marks a retry only while `task_running`, decided under the state lock, and the negotiation task clears `task_running` under that lock as it sets `Idle`. With the test hooks, `negotiation_gap::set` (exported in `rtc_engine/mod.rs`) holds the finished task back | Upstream [livekit/rust-sdks#1748](https://github.com/livekit/rust-sdks/issues/1748): the state went to `Idle` before `task_running` was cleared, so a request in between was parked in `PendingRetry` and never run. That session then published nothing more: a share or camera looked live to its owner and nobody else saw it ([#1601](https://github.com/semaphore-chat/semaphore-chat/issues/1601)). `tests/negotiation_race.rs` (run by `proof/test-voice.sh`, also in PR CI) widens the gap and fails without the fix |

### Mutes reach the server in order

Marked `Semaphore patch`.

| File | Change | Why |
|---|---|---|
| `src/room/participant/mod.rs` | A local mute or unmute still starts its own task (`send_mute_state`), but the tasks take turns on a lock per participant, and each sends the publication's state read once it has its turn, not the value of the change that started it. With the test hooks, `participant::mute_gap::hold_next` holds one mute back between the read and the send | Upstream spawns unordered tasks with fixed values, so a mute could arrive after the unmute that followed it: the app showed the mic open while the server had it muted and nobody heard it ([#1847](https://github.com/semaphore-chat/semaphore-chat/issues/1847)). Likeliest over a reconnect, where the requests wait and are released together. `tests/voice.rs` (`an_unmute_right_after_a_slow_mute_is_what_the_server_keeps`) fails without the lock. Worth offering upstream |

### Ours: a published track's audio bitrate

Marked `Semaphore patch`.

| File | Change | Why |
|---|---|---|
| `src/room/publication/local.rs` | `LocalTrackPublication::set_audio_max_bitrate`: sets the sender's `maxBitrate` in place and the publish options a full reconnect republishes with | A voice channel's bitrate can change during a call. The SDK exposes neither the sender nor the options, and republishing would drop the sound. `tests/mic_bitrate.rs` measures what is sent |

### Ours: backup codecs

Marked `Semaphore patch`. livekit-client's `backupCodec`, which 0.10.1 doesn't have: a track
published in one codec (H.264 for screen shares) that viewers who can't decode it get in another
(VP8), with the second sender created only when the SFU asks for it.

| File | Change | Why |
|---|---|---|
| `src/room/options.rs` | `TrackPublishOptions::backup_codec` (VP8 or H264, never the primary) and `backup_codec_policy` (`BackupCodecPolicy`, the protocol's three) | The API |
| `src/room/participant/local_participant.rs` | `publish_track` announces both codecs in `simulcast_codecs`, the backup with an empty cid and as one layer, the top one's size and bitrate, quality HIGH (`unpublished_codec_layers`). `publish_backup_codec` adds a second libwebrtc track on the same source, sends an `AddTrackRequest` with the publication's sid and the new cid, and adds a sender for it with the backup's codec and the primary's layers, on whatever encoder makes that codec. `unpublish_track` removes that sender too. The backup's state is per track and outlives a publication (a full reconnect republishes the same track under a new sid), so an unpublish starts a new generation: a publish still in flight from before it neither blocks the new publication's backup nor survives (its sender is removed when it completes). A failed backup publish is retried twice, 1 s then 2 s later, while the SFU still asks for it | livekit-client's `publishAdditionalCodecForTrack`. Until the backup's media arrives the SFU maps a viewer's request through the announced layers, and from LiveKit 1.14 it drops the layer numbers a client sends: with two layers announced, the request maps to none and the backup is never asked for. One HIGH layer matches any request; the second `AddTrackRequest` replaces it with the real layers. Upstream [livekit/livekit#5340](https://github.com/livekit/livekit/pull/5340) (server side) would make the single layer unnecessary once it is in every server we support |
| `src/room/mod.rs` | `handle_subscribed_quality_update` routes the backup codec's qualities to the backup's sender and starts `publish_backup_codec` the first time one of its layers is enabled. With a backup announced, a primary missing from an update is left alone instead of getting another codec's qualities | Dynacast per codec |
| `src/room/track/local_video_track.rs` | The backup's track and transceiver (`BackupSender`), its last qualities (re-applied after renegotiation, and on a publish that finishes after they arrive), its enabled state following the primary's (mute, enable, disable); `apply_layers_to_sender` shared by both senders | |
| `src/rtc_engine/rtc_session.rs` | An AddTrack the SFU refuses (its `RequestResponse`, e.g. `NOT_FOUND` for a backup whose sid has gone) ends that `add_track` at once, with the reason | It otherwise waited out the 10 s publish timeout |
| `src/rtc_engine/rtc_session.rs`, `src/rtc_engine/mod.rs` | `create_backup_sender` over a bare libwebrtc track (it doesn't replace the primary's bitrate figure for the offer). The primary's codec preferences list the backup codec after the primary | The SFU lets a viewer fall back only to codecs the primary's media section negotiated; the sender still encodes the first, the primary. Under the `Regression` policy the SFU can also move the primary sender itself to the backup codec |
| `src/rtc_engine/rtc_session.rs`, `Cargo.toml` | Feature `semaphore-test-hooks`: `rtc_engine::receive_codec_filter::set(&["h264"])` stops new single-PC connections offering to receive those codecs | `tests/backup_codec.rs` needs a viewer that can't decode H.264. Only that test's dev-dependency turns the feature on |

### Ours: the start bitrate stays out of the sections we receive on

Marked `Semaphore patch`, in `src/rtc_engine/peer_transport.rs`. Upstream (still on its `main`,
2026-12-22) writes `x-google-start-bitrate` into every video codec of the first offer that carries
our video. On a single peer connection that offer also holds the sections we receive on, so
publishing changed their codec parameters, and libwebrtc rebuilt the receive stream of every remote
video (`WebRtcVideoReceiveStream::ReconfigureCodecs` compares decoders with their parameters). It
happened once per connection, with the first camera or share, because the hint is written once.

In M150 that can lose the picture. `Call::DeliverRtpPacket` finds a packet's stream on the network
thread and hands it to the worker thread, which is busy rebuilding. The packet then has no stream,
`MaybeCreateDefaultReceiveStream` tries to add one for an SSRC that exists, fails, and still calls
`SetSink(ssrc, default_sink_)` with no default sink. The remote video is decoded and not drawn
("VideoReceiveStreamInterface not connected to a VideoSink") until it is subscribed again. That last
step is read from libwebrtc's source and matches a 0.14.1 user's log line by line; it is a race that
48 calls against a local server, with software codecs, didn't hit. The rebuild happened in every one.

`munge_senders_start_bitrate` writes the hint only into video sections that may send
(not `recvonly` or `inactive`), so receive streams aren't touched. `tests/share_while_watching.rs` in
`semaphore-media-livekit` (run by `proof/test-voice.sh`, also in PR CI) watches a video while our
share or camera starts and stops: every picture must go on, from a receive stream that was not
rebuilt. On a rebase that loses this hunk, it fails. `tests/start_bitrate_hint.rs` checks which
sections get the hint, through `rtc_engine::munge_senders_start_bitrate` (feature
`semaphore-test-hooks`); it needs no server.

The first video offer therefore gives one payload type different parameters in different sections of
the bundle. libwebrtc logs that as an error, "Bundled payload type collision: A BUNDLE group
contains a codec collision between ...", and carries on. It refuses the description only with the
field trial `WebRTC-SdpBundlePayloadTypeCollisionCheck`, which we don't set (Opus has the same
mismatch in every offer). If a libwebrtc bump turns that check on, `set_local_description` fails and
the first share or camera with it, so look for that line and the trial at each bump.

### Ours: the publisher connection's maximum bitrate

Marked `Semaphore patch`. `RoomOptions::publisher_max_bitrate_bps` (default `None`, upstream's
behaviour): `RtcSession::connect` calls `PeerConnection::set_bitrate` with that maximum on the
publisher connection, so every session of a full reconnect gets it on its new connection too. The
engine sets 100 Mbps (`publish::PUBLISHER_MAX_BITRATE_BPS`).

| File | Change | Why |
|---|---|---|
| `src/room/mod.rs`, `src/rtc_engine/mod.rs` | `RoomOptions::publisher_max_bitrate_bps`, carried in `EngineOptions` | The API |
| `src/rtc_engine/rtc_session.rs` | `apply_publisher_max_bitrate` on the publisher connection in `connect`, logged; a failure is a warning, not fatal | Without a maximum on the connection (no `SetBitrate`, no `b=AS`, no `x-google-max-bitrate`), libwebrtc's probe controller never probes above `kDefaultMaxProbingBitrate`, 5 Mbps. A sender whose encoders undershoot their targets then keeps an estimate of 1.5x what it sends (`AimdRateControl`'s throughput limit), and a 3440x1440@60 share's top layer stayed near 2 Mbps ([#1156](https://github.com/semaphore-chat/semaphore-chat/issues/1156)). With a maximum, probes go up to twice the published encodings' total (libwebrtc's own cap), and screen-share ALR probing works |

`tests/share_bitrate.rs` in `semaphore-media-livekit` checks it through a real SFU: a 1080p60
share's estimate passes 8 Mbps, and the cap comes back after a full reconnect (estimate above 8 Mbps
for 3 samples in a row; with the cap on the first connection only, it stays at 5.6-6.1 Mbps and the
test fails). `proof/test-share-bitrate.sh` runs those two with OpenH264, also in PR CI; on a rebase
that loses the `rtc_session.rs` hunk, they fail. `proof/test-video.sh` with `NVENC=1` adds an NVENC
3440x1440@60 share whose top layer passes 10 Mbps within 15 s.

`tests/backup_codec.rs` in `semaphore-media-livekit` (run by `proof/test-backup-codec.sh`, with the
pinned OpenH264, and in PR CI after Verify) publishes an H.264 share with a VP8 backup through a
real SFU: a viewer without H.264 decodes VP8 under the `Simulcast` and `Regression` policies, a
viewer with H.264 gets H.264 while the backup is never sent, unpublishing stops the VP8, a full
reconnect brings the backup back under the new sid, and the VP8 layers pause when their last viewer
leaves. The vendored crates' own unit tests can't run here (they
aren't workspace members), so the checks live there.

`tests/keep_top_layer.rs` in `semaphore-media-livekit` (run by `proof/test-encoder-tap.sh`, with the
pinned OpenH264, and in PR CI after Verify) publishes a tapped H.264 share with nobody watching: the
tap goes quiet once dynacast pauses it, gets the top layer at full size with
`set_keep_top_layer`, also after a renegotiation and a full reconnect, and nothing from the camera.

`tests/teardown.rs` in `semaphore-media-livekit` (run by `proof/test-teardown.sh`) proves the runtime
goes. A single participant alone in a room never leaked, which is why 0.10.1's own lifecycle tests
didn't see it. At the bump, `libwebrtc` 0.4.1 and `webrtc-sys` 0.3.54 come with it, so the two
patches above need rebasing too (see below).

## `patches/gpui-base.patch`

`gpui-base` 0.9.0 (gpui-kit, Apache-2.0). The single-line input already draws decoration layers
(`InputExtras::decoration_layers`), but the textarea mode has no extras, so nothing outside the crate
can underline a range of a `TextareaState`. The composer's spellcheck needs exactly that. gpui also has
Linux primary-selection support (`App::read_from_primary` / `write_to_primary`), but the field never
uses it, and the needed methods are private, so middle-click paste and selection publishing are here
too.

| File | Change | Why |
|---|---|---|
| `src/dialog.rs` | `Dialog::label`: written on the host element, which has the dialog role | The kit's panel has no role, so a label there is left out of the accessibility tree and every dialog was unnamed (#1360) |
| `src/input/base/kind.rs` | `TextareaMode` gets `TextareaExtras`: a list of `TextDecoration`s returned as its decoration layer. An edit drops the decorations it touches and shifts the ones after it; resetting the text clears them | Underlines must never sit on the wrong letters between an edit and the next check (300 ms later) |
| `src/input/editor/decorations.rs` | `normalize` is `pub(crate)` | `set_text_decorations` clamps the ranges to char boundaries the same way the input does |
| `src/input/textarea/mod.rs` | `InputBaseState<TextareaMode>::set_text_decorations` and `text_decorations` | The public API. Setting the same list again doesn't redraw |
| `src/input/base/state.rs`, `src/input/base/element.rs` | Linux and FreeBSD only: a middle press pastes the primary selection's text at the pointer in an editable field, as one undo step; a left release that ends a mouse selection writes its text to primary, unless the field is masked or the selection is empty. Releases outside the field use the window-level handler | Middle-click paste and primary selection, as other Linux apps do. Masked fields never publish their text; empty selections never clear primary |

Drop the decorations when gpui-kit exposes them on the textarea itself, and the rest when its fields
use the primary selection.

## `patches/zbus-4.patch` and `patches/zvariant-4.patch`

zbus 4.4.0 (`vendor/zbus-4`) and zvariant 4.2.0 (`vendor/zvariant-4`), both MIT, for
`keyring` 3 with `secret-service` 4. zbus 5 and zvariant 5 come from crates.io with both fixes
(5.19.1 and 5.15.2 or newer). `rigs/zbus-patch/tests/unknown_fields.rs` tests both fixes in both
majors, and its `v4` tests fail without the patches. Changes are marked `Semaphore patch`.

**zbus**, what zbus 6.9.0 changed for
[RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724): a received header field with
a code zbus doesn't know is skipped instead of failing the connection. Code 0 stays an error.

| File | Change |
|---|---|
| `src/message/field.rs` | `FieldCode` gains `Invalid = 0` and `Unknown`, which takes every other code; `Invalid` is an error |
| `src/message/fields.rs` | `Unknown` fields are dropped |

Unlike 6.9.0, the value of an unknown field is still decoded before it is dropped, so one that isn't
a valid D-Bus value is still an error.

**zvariant**, what zvariant 5.15.2 changed for
[RUSTSEC-2026-0741](https://rustsec.org/advisories/RUSTSEC-2026-0741) that applies to 4.2.0:

| File | Change |
|---|---|
| `src/structure.rs` | Converting a `Structure` to a tuple with more fields returns `Error::IncorrectType` instead of panicking |

- The advisory's memory use (each container of a deserialized `Value` holding its own copy of its
  signature) is not in 4.2.0: a deserialized signature is reference counted, and every container
  slices the same one.
- `zvariant_derive` 4.2.0 generates the same panic for a struct with named fields that derives
  `Value` or `OwnedValue`. It is not patched: no such struct is compiled against it (zbus 4.4.0,
  `zbus_names` 3 and `secret-service` 4 derive them on one-field structs only, outside zbus's
  tests). Patch it too if a dependency on zvariant 4 is added or changed.

**Advisories don't cover these copies.** `cargo deny` doesn't look a path crate up in the advisory
database, so a new zbus or zvariant notice does not fail CI for them. It shows up for the crates.io
versions, on [zbus](https://rustsec.org/packages/zbus.html) and
[zvariant](https://rustsec.org/packages/zvariant.html) at rustsec.org and in zbus's release notes.
Look there when either, or a crate that depends on them, is bumped, and for each notice check
whether 4.4.0 or 4.2.0 has the code, and patch these copies if so. The same goes for notices found
by GitHub's alerts, which may not list a path crate either.

**When they go.** Once nothing depends on zbus 4, delete both copies, their `series` lines, patches,
`[patch.crates-io]` entries and `rigs/zbus-patch`'s zbus 4 half; `scripts/check-zbus-patched.sh`
stays until nothing can resolve to a version without either fix. Holding them back now: `keyring` 3
requires `secret-service` 4, which requires zbus 4. The guard fails when a copy is no longer used,
and when a bump takes a version without the fix from crates.io.

## Things learned while writing them

- **The PipeWire fd is taken over, not duplicated.** Closing it after `CameraCapturer::new`
  breaks the session (`recvmsg ... Bad file descriptor`), so the API takes an `OwnedFd`.
- **libwebrtc drops PipeWire cameras whose modes it can't list.** It keeps a node only if it has
  `media.role = Camera` and a `node.description`, and only if its `EnumFormat` has fixed sizes and
  frame rates. PipeWire's own `videotestsrc` offers ranges, so it never shows up;
  `rigs/fake-camera` offers one fixed mode, as WirePlumber presents a real webcam.
- **libwebrtc reads a header on every camera buffer** and crashes in `ProcessBuffers` without one,
  so a producer must offer `SPA_META_Header`. Real cameras do.

## On a livekit bump

1. Move `series` to the new versions and checksums, then run `vendor.sh`. Where a patch no longer
   applies, redo that change by hand from the tables above.
2. Check upstream first: drop anything it now has (a camera binding or `SetMaxFrameRate` would
   make the matching part unnecessary).
3. Rebuild the patches: vendor the new versions unpatched into a scratch directory, then
   `diff -ruN a b` against the edited `vendor/` copy, with paths `a/...` and `b/...` (no
   timestamps). Then run `vendor.sh --check`.
4. Run `scripts/capture-probe.sh` (screens, cameras and the portal's restore token, headless) and
   `scripts/in-image.sh sh scripts/check-webrtc-windows.sh -p semaphore-media-livekit --example capture_probe`.
   The `windows-link` CI job compiles the C++ for Windows.
