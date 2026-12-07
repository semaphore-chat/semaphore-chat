# Running the NVENC encode test on real NVIDIA hardware

`crates/semaphore-media-livekit/tests/nvenc.rs` checks the NVENC H.264 encoder
(`third_party/vendor/webrtc-sys/src/nvidia/*`, patched as `third_party/patches/webrtc-sys.patch`):
the file-only guess, the probe, 300 frames in two simulcast layers through the encoder factory
(every slice header parsed by `tests/common/h264.rs`), and that no CUDA context survives the last
encoder. CI has no GPU, so the encode test skips there.

What it needs: x86-64 Linux, an NVIDIA GPU whose driver has NVENC (any RTX-class card),
`/proc/driver/nvidia/version`, and the driver's `libcuda.so.1`, `libnvidia-encode.so.1` and
`libnvcuvid.so.1` (Docker's `nvidia` runtime mounts them; `--gpus all` is not enough without the
`video` capability, which is what holds `libnvidia-encode`).

1. Run the test in the pinned build image with the GPU (from the repo root):

   ```
   NATIVE_DOCKER_ARGS="--gpus all -e NVIDIA_DRIVER_CAPABILITIES=compute,video,utility" \
     native/scripts/in-image.sh cargo test --locked -p semaphore-media-livekit --test nvenc
   ```

   `--gpus all` needs Docker's `nvidia` runtime. `utility` gives the container `nvidia-smi`, which
   the test uses to check that its process disappears from the driver's compute list after the
   encoders are released.

2. `SEMAPHORE_NVENC_REQUIRED=1` turns "no encoder here" into a failure instead of a skip. It has
   to be passed into the container, so put it in `NATIVE_DOCKER_ARGS` with the others:

   ```
   NATIVE_DOCKER_ARGS="--gpus all -e NVIDIA_DRIVER_CAPABILITIES=compute,video,utility \
     -e SEMAPHORE_NVENC_REQUIRED=1" \
     native/scripts/in-image.sh cargo test --locked -p semaphore-media-livekit --test nvenc -- --nocapture
   ```

   A pass prints the guess, `probe: available=true ...`, `implementation: ...`, and
   `test result: ok`.

Why the context check is trustworthy: `nvidia-smi --query-compute-apps=pid,used_memory` lists
every process the driver has a CUDA context or NVENC session for, so the test's own PID appearing
means a context exists and its absence means none does. The test waits up to two seconds for the
driver to drop the released context, then requires the PID to be gone. It first checks that
building the encoder factory list (what a call does) maps neither `libcuda` nor
`libnvidia-encode`, from `/proc/self/maps`, so a call that never shares never wakes the GPU.

The probe briefly creates a context to open an encode session and query the H.264 capabilities;
it destroys that context before returning, so it is not the shared one the encoders use.
