// Semaphore patch: Cisco's OpenH264 binary, loaded at runtime. See
// src/openh264/openh264_library.h.

#pragma once

#include "rust/cxx.h"

namespace livekit_ffi {

// Loads the library at `path` (a full path) for the rest of the process and
// returns its version; throws with the reason if it can't.
rust::String openh264_load(rust::Str path);

// The loaded library's version, or "" when none is loaded.
rust::String openh264_version();

}  // namespace livekit_ffi
