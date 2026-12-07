// Semaphore patch: the VA-API H.264 encoder, probed only when asked. See
// src/vaapi.rs.

#pragma once

#include "rust/cxx.h"

namespace livekit_ffi {
struct VaapiProbe;
struct VaapiGuess;

bool vaapi_compiled_in();
VaapiProbe vaapi_probe();
VaapiProbe vaapi_probe_state();
VaapiGuess vaapi_likely();
VaapiGuess vaapi_likely_in(rust::Str sys_class_drm,
                           rust::Slice<const rust::String> driver_dirs,
                           rust::Str driver_name);
}  // namespace livekit_ffi
