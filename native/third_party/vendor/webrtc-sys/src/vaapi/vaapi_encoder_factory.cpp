#include "vaapi_encoder_factory.h"

#include <memory>
#include <iostream>

#include "h264_encoder_impl.h"
#include "rtc_base/logging.h"

#if defined(WIN32)
#include "vaapi_display_win32.h"
using VaapiDisplay = livekit_ffi::VaapiDisplayWin32;
#elif defined(__linux__)
#include "vaapi_display_drm.h"
using VaapiDisplay = livekit_ffi::VaapiDisplayDrm;
#endif

namespace webrtc {

VAAPIVideoEncoderFactory::VAAPIVideoEncoderFactory() {
  std::map<std::string, std::string> baselineParameters = {
      {"profile-level-id", "42e01f"},
      {"level-asymmetry-allowed", "1"},
      {"packetization-mode", "1"},
  };
  supported_formats_.push_back(SdpVideoFormat("H264", baselineParameters));
  /*
  std::map<std::string, std::string> highParameters = {
      {"profile-level-id", "4d0032"},
      {"level-asymmetry-allowed", "1"},
      {"packetization-mode", "1"},
  };

  supported_formats_.push_back(SdpVideoFormat("H264", highParameters));
  */
}

VAAPIVideoEncoderFactory::~VAAPIVideoEncoderFactory() {}

// Semaphore patch: never opens a display. Upstream opened one here, which the
// encoder factory did when a call started; on NVIDIA's VA driver that built a
// CUDA context for the rest of the process. Before the probe has run (the app
// runs it when a screen share starts) this answers from files alone
// (VaapiLikely), because a peer connection only ever offers the formats listed
// when it was made; once it has run, it answers with what the probe found.
bool VAAPIVideoEncoderFactory::IsSupported() {
  switch (livekit_ffi::VaapiProbeState().state) {
    case livekit_ffi::VaapiState::kNotProbed:
      return livekit_ffi::VaapiLikely();
    case livekit_ffi::VaapiState::kAvailable:
      return true;
    case livekit_ffi::VaapiState::kUnavailable:
      return false;
  }
  return false;
}

std::unique_ptr<VideoEncoder> VAAPIVideoEncoderFactory::Create(
    const Environment& env,
    const SdpVideoFormat& format) {
  // An encoder is only made to encode, so probing here is still lazy; the app
  // normally probed already, off this thread. Nothing (and a fallback to
  // another encoder) when the probe found no encoder.
  if (livekit_ffi::ProbeVaapi().state != livekit_ffi::VaapiState::kAvailable) {
    return nullptr;
  }
  for (const auto& supported_format : supported_formats_) {
    if (format.IsSameCodec(supported_format)) {
      return std::make_unique<VAAPIH264EncoderWrapper>(env, format);
    }
  }
  return nullptr;
}

std::vector<SdpVideoFormat> VAAPIVideoEncoderFactory::GetSupportedFormats()
    const {
  if (!IsSupported()) {
    return {};
  }
  return supported_formats_;
}

std::vector<SdpVideoFormat> VAAPIVideoEncoderFactory::GetImplementations()
    const {
  return GetSupportedFormats();
}

}  // namespace webrtc
