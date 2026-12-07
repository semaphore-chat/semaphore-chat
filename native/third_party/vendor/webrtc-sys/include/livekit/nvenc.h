// Semaphore patch: the NVENC H.264 encoder, probed only when asked. See src/nvenc.rs.

#pragma once

#include "rust/cxx.h"

namespace livekit_ffi {
struct NvencProbe;
struct NvencGuess;

bool nvenc_compiled_in();
NvencProbe nvenc_probe();
NvencProbe nvenc_probe_state();
NvencGuess nvenc_likely();
NvencGuess nvenc_likely_in(rust::Str proc_version,
                           rust::Slice<const rust::String> library_dirs);
}  // namespace livekit_ffi
