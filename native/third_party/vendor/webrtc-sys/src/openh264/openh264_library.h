// Semaphore patch: Cisco's OpenH264 binary, loaded at runtime by full path.
//
// The prebuilt libwebrtc compiles OpenH264 from source, but only Cisco's own
// binary, downloaded separately, carries Cisco's patent licence. So the
// statically compiled copy is never referenced (webrtc::H264Encoder is not
// used anywhere), and this loader opens the library the app was given and
// resolves its entry points by name. The headers in wels/ are the ones of the
// version the app pins; a library of another major.minor is refused, because
// the parameter structs can change between them.

#pragma once

#include <string>

#include "wels/codec_api.h"

namespace livekit_ffi {

struct OpenH264Api {
  int (*create_encoder)(ISVCEncoder** encoder);
  void (*destroy_encoder)(ISVCEncoder* encoder);
  std::string version;
  std::string path;
};

// Loads the library at `path` for the rest of the process. Loading the same
// path again succeeds; another path once one is loaded fails, since encoders
// may be using the first. Returns the library's version ("2.7.0"); throws
// std::runtime_error with the reason on failure.
std::string LoadOpenH264(const std::string& path);

// The loaded library, or nullptr.
const OpenH264Api* LoadedOpenH264();

}  // namespace livekit_ffi
