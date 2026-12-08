// Semaphore patch: see mediafoundation_encoder_factory.h.

#include "mediafoundation_encoder_factory.h"

#include <memory>
#include <utility>

#include "mediafoundation_common.h"
#include "mediafoundation_h264_encoder.h"
#include "rtc_base/logging.h"

namespace webrtc {

MediaFoundationVideoEncoderFactory::MediaFoundationVideoEncoderFactory() {
  supported_formats_.push_back(
      SdpVideoFormat("H264", {{"profile-level-id", "42e01f"},
                              {"level-asymmetry-allowed", "1"},
                              {"packetization-mode", "1"}}));
}

bool MediaFoundationVideoEncoderFactory::IsSupported() {
  return livekit_ffi::mediafoundation::Available();
}

std::unique_ptr<VideoEncoder> MediaFoundationVideoEncoderFactory::Create(
    const Environment& env,
    const SdpVideoFormat& format) {
  if (!IsSupported()) {
    return nullptr;
  }
  for (const auto& supported : supported_formats_) {
    if (format.IsSameCodec(supported)) {
      // Activation is deliberately left to InitEncode: the
      // SimulcastEncoderAdapter creates one encoder per layer, and a share that
      // never starts must not have touched the GPU.
      return std::make_unique<MediaFoundationH264Encoder>(env, format);
    }
  }
  return nullptr;
}

std::vector<SdpVideoFormat>
MediaFoundationVideoEncoderFactory::GetSupportedFormats() const {
  // Advertise H.264 whenever an encoder MFT exists, checked from the registry
  // only. A peer connection reads this list when it is made, so gating it on
  // the share-start probe (or on one successful enumeration at construction)
  // could leave H.264 out of the offer while the publish path, which asks
  // again later, believes Media Foundation is available. Create() still
  // requires a usable encoder (`IsSupported`), so an MFT the probe rejected is
  // never activated to encode.
  if (!livekit_ffi::mediafoundation::Exists()) {
    return {};
  }
  return supported_formats_;
}

std::vector<SdpVideoFormat>
MediaFoundationVideoEncoderFactory::GetImplementations() const {
  return GetSupportedFormats();
}

}  // namespace webrtc
