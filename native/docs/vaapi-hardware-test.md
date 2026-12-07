# Running the VA-API encode test on real Intel hardware

`crates/semaphore-media-livekit/tests/vaapi.rs` encodes 300 frames in two simulcast layers through
the VA-API encoder and parses every slice header (`tests/common/h264.rs`). CI has no GPU, so the
encode test skips there. Run it by hand after any change to the VA-API patch (`third_party/patches/webrtc-sys.patch`,
`src/vaapi/*`).

What it needs: x86-64 Linux, an Intel GPU on the `i915` or `xe` kernel driver, `/dev/dri`, and
the iHD VA driver (`intel-media-driver`) with `libva` and `libva-drm`. The build image doesn't ship
iHD, so build there and run the binary somewhere that has it:

1. Build the test binary in the image (from the repo root):

   ```
   native/scripts/in-image.sh cargo test --locked -p semaphore-media-livekit --test vaapi --no-run
   ```

   It prints `Executable tests/vaapi.rs (/cache/target/debug/deps/vaapi-<hash>)`. Copy it out of
   the image's cache into the checkout:

   ```
   native/scripts/in-image.sh cp /cache/target/debug/deps/vaapi-<hash> ./vaapi-test
   ```

   (`native/vaapi-test`; don't commit it.)

2. Run it on the Intel machine, on the host or in a container with `/dev/dri` passed in (for
   example `--device /dev/dri`, plus the render group) and the iHD driver installed. Check first
   that `vainfo` lists `VAProfileH264ConstrainedBaseline` with `VAEntrypointEncSlice` or
   `VAEntrypointEncSliceLP`.

   ```
   SEMAPHORE_VAAPI_REQUIRED=1 ./vaapi-test --nocapture
   ```

   `SEMAPHORE_VAAPI_REQUIRED=1` turns "no encoder here" into a failure instead of a skip. A pass
   prints `VA-API on /dev/dri/renderD<n> (<driver vendor string>)` and `test result: ok. 4 passed`.

AMD (`amdgpu`, Mesa's `radeonsi` VA driver) works the same way. On a machine with an NVIDIA GPU
as well, the probe skips the NVIDIA node and a `LIBVA_DRIVER_NAME` that isn't the Intel node's
driver; unset it for this run.
