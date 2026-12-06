// Semaphore patch: an H.264 Constrained Baseline encoder over Cisco's OpenH264
// binary, loaded at runtime (openh264_library.h).
//
// One stream per encoder: it reports no simulcast support, so the
// SimulcastEncoderAdapter gives each layer its own instance. No B-frames
// (Baseline has none), one slice per frame (packetization-mode 1), SPS and PPS
// ids constant, and no periodic keyframes: an IDR only on the first frame, when
// a layer resumes, and when the receiver asks (PLI/FIR).

#pragma once

#include <memory>
#include <vector>

#include "api/environment/environment.h"
#include "api/video_codecs/sdp_video_format.h"
#include "api/video_codecs/video_encoder.h"
#include "api/video_codecs/video_encoder_factory.h"

namespace livekit_ffi {

class OpenH264EncoderFactory : public webrtc::VideoEncoderFactory {
 public:
  // H264 Constrained Baseline, level 3.1, packetization-mode 1, while a
  // library is loaded; nothing otherwise.
  std::vector<webrtc::SdpVideoFormat> GetSupportedFormats() const override;

  std::unique_ptr<webrtc::VideoEncoder> Create(
      const webrtc::Environment& env,
      const webrtc::SdpVideoFormat& format) override;
};

// The format the factory advertises.
webrtc::SdpVideoFormat OpenH264Format();

}  // namespace livekit_ffi
