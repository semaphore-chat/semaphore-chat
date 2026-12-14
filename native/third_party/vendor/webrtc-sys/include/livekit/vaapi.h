// Semaphore patch: the VA-API H.264 encoder, probed only when asked. See
// src/vaapi.rs.

#pragma once

#include "rust/cxx.h"

namespace livekit_ffi {
struct VaapiProbe;
struct VaapiGuess;
struct VaapiCandidate;

bool vaapi_compiled_in();
VaapiProbe vaapi_probe();
VaapiProbe vaapi_probe_state();
VaapiGuess vaapi_likely();
VaapiGuess vaapi_likely_in(rust::Str sys_class_drm,
                           rust::Slice<const rust::String> driver_dirs,
                           rust::Str driver_name);

/// Every render node a VA driver could serve here, from files alone. Opens
/// nothing.
rust::Vec<VaapiCandidate> vaapi_candidates();

/// The render node the next probe tries first; empty keeps /dev/dri order.
void vaapi_set_preferred_device(rust::String device);
}  // namespace livekit_ffi
