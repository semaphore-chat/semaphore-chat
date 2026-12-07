// Semaphore patch: see src/video_decoder_probe.rs.

#include "livekit/video_decoder_probe.h"

#include <algorithm>
#include <cctype>
#include <cstdint>
#include <memory>
#include <optional>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

#include "api/environment/environment.h"
#include "api/environment/environment_factory.h"
#include "api/video/encoded_image.h"
#include "api/video/render_resolution.h"
#include "api/video/video_frame.h"
#include "api/video/video_frame_type.h"
#include "api/video_codecs/sdp_video_format.h"
#include "api/video_codecs/video_decoder.h"
#include "api/video_codecs/video_decoder_factory.h"
#include "livekit/video_decoder_factory.h"
#include "modules/video_coding/include/video_error_codes.h"
#include "webrtc-sys/src/video_decoder_probe.rs.h"

namespace livekit_ffi {

namespace {

bool SameName(const std::string& a, const std::string& b) {
  return a.size() == b.size() &&
         std::equal(a.begin(), a.end(), b.begin(), [](char x, char y) {
           return std::tolower(static_cast<unsigned char>(x)) ==
                  std::tolower(static_cast<unsigned char>(y));
         });
}

class Collector : public webrtc::DecodedImageCallback {
 public:
  int32_t Decoded(webrtc::VideoFrame& frame) override { return Store(frame); }

  int32_t Decoded(webrtc::VideoFrame& frame,
                  int64_t /*decode_time_ms*/) override {
    return Store(frame);
  }

  void Decoded(webrtc::VideoFrame& frame,
               std::optional<int32_t> /*decode_time_ms*/,
               std::optional<uint8_t> /*qp*/) override {
    Store(frame);
  }

  int32_t Store(webrtc::VideoFrame& frame) {
    DecoderProbeOutputFrame out;
    out.width = static_cast<uint32_t>(frame.width());
    out.height = static_cast<uint32_t>(frame.height());
    out.rtp_timestamp = frame.rtp_timestamp();
    frames.push_back(std::move(out));
    return WEBRTC_VIDEO_CODEC_OK;
  }

  rust::Vec<DecoderProbeOutputFrame> frames;
};

}  // namespace

DecoderProbeResult decode_probe(const DecoderProbeConfig& config) {
  const std::string codec_name(config.codec);
  if (!SameName(codec_name, "H264")) {
    throw std::runtime_error("the probe decodes H264, not " + codec_name);
  }
  if (config.width == 0 || config.height == 0 || config.width > 65535 ||
      config.height > 65535) {
    throw std::runtime_error("the stream's size must be 1 to 65535 per side");
  }
  if (config.frames.empty()) {
    throw std::runtime_error("no frames to decode");
  }

  webrtc::Environment env = webrtc::CreateEnvironment();
  // The same factory the peer connections get: NVDEC first, then software.
  VideoDecoderFactory factory;
  std::optional<webrtc::SdpVideoFormat> format;
  for (const auto& supported : factory.GetSupportedFormats()) {
    if (SameName(supported.name, "H264")) {
      format = supported;
      break;
    }
  }
  if (!format) {
    throw std::runtime_error("no H264 decoder on this host");
  }

  std::unique_ptr<webrtc::VideoDecoder> decoder = factory.Create(env, *format);
  if (!decoder) {
    throw std::runtime_error("the factory created no H264 decoder");
  }

  webrtc::VideoDecoder::Settings settings;
  settings.set_codec_type(webrtc::kVideoCodecH264);
  settings.set_number_of_cores(4);
  settings.set_max_render_resolution(webrtc::RenderResolution(
      static_cast<int>(config.width), static_cast<int>(config.height)));
  if (!decoder->Configure(settings)) {
    throw std::runtime_error("the H264 decoder failed to configure");
  }

  Collector collector;
  decoder->RegisterDecodeCompleteCallback(&collector);
  for (size_t i = 0; i < config.frames.size(); ++i) {
    const DecoderProbeFrame& input = config.frames[i];
    webrtc::EncodedImage image;
    image.SetEncodedData(webrtc::EncodedImageBuffer::Create(
        input.data.data(), input.data.size()));
    image._encodedWidth = config.width;
    image._encodedHeight = config.height;
    image.SetRtpTimestamp(input.rtp_timestamp);
    image.SetFrameType(input.keyframe ? webrtc::VideoFrameType::kVideoFrameKey
                                      : webrtc::VideoFrameType::kVideoFrameDelta);
    const int32_t result = decoder->Decode(image, /*render_time_ms=*/0);
    if (result != WEBRTC_VIDEO_CODEC_OK) {
      decoder->Release();
      throw std::runtime_error("Decode failed with " + std::to_string(result) +
                               " at frame " + std::to_string(i));
    }
  }

  DecoderProbeResult out;
  const webrtc::VideoDecoder::DecoderInfo info = decoder->GetDecoderInfo();
  out.implementation = rust::String(info.implementation_name);
  out.hardware_accelerated = info.is_hardware_accelerated;
  decoder->Release();
  out.frames = std::move(collector.frames);
  return out;
}

}  // namespace livekit_ffi
