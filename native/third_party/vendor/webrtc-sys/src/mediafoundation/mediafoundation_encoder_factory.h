// Semaphore patch: the Media Foundation H.264 encoder's factory (Windows only).
// See mediafoundation_common.h.

#ifndef MEDIAFOUNDATION_MEDIAFOUNDATION_ENCODER_FACTORY_H_
#define MEDIAFOUNDATION_MEDIAFOUNDATION_ENCODER_FACTORY_H_

#include <memory>
#include <vector>

#include "api/environment/environment.h"
#include "api/video_codecs/sdp_video_format.h"
#include "api/video_codecs/video_encoder_factory.h"

namespace webrtc {

class MediaFoundationVideoEncoderFactory : public VideoEncoderFactory {
 public:
  MediaFoundationVideoEncoderFactory();
  ~MediaFoundationVideoEncoderFactory() override = default;

  /// Whether an H.264 encoder MFT exists (or, after the share-start probe,
  /// works). Enumeration only: no MFT is activated and no GPU device is made.
  static bool IsSupported();

  std::unique_ptr<VideoEncoder> Create(const Environment& env,
                                       const SdpVideoFormat& format) override;

  std::vector<SdpVideoFormat> GetSupportedFormats() const override;

  std::vector<SdpVideoFormat> GetImplementations() const override;

 private:
  std::vector<SdpVideoFormat> supported_formats_;
};

}  // namespace webrtc

#endif  // MEDIAFOUNDATION_MEDIAFOUNDATION_ENCODER_FACTORY_H_
