// Semaphore patch: the cxx side of src/openh264.rs.

#include "livekit/openh264.h"

#include <string>

#include "openh264/openh264_library.h"

namespace livekit_ffi {

rust::String openh264_load(rust::Str path) {
  return rust::String(LoadOpenH264(std::string(path)));
}

rust::String openh264_version() {
  const OpenH264Api* api = LoadedOpenH264();
  return rust::String(api ? api->version : std::string());
}

}  // namespace livekit_ffi
