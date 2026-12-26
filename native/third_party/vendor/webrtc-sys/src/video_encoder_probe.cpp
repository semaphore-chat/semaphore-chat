// Semaphore patch: see src/video_encoder_probe.rs.

#include "livekit/video_encoder_probe.h"

#include <algorithm>
#include <cctype>
#include <cstdint>
#include <map>
#include <optional>
#include <memory>
#include <stdexcept>
#include <string>
#include <vector>

#include "api/environment/environment.h"
#include "api/environment/environment_factory.h"
#include "api/video/encoded_image.h"
#include "api/video/i420_buffer.h"
#include "api/video/video_bitrate_allocation.h"
#include "api/video/video_codec_type.h"
#include "api/video/video_frame.h"
#include "api/video/video_frame_type.h"
#include "api/video_codecs/sdp_video_format.h"
#include "api/video_codecs/video_codec.h"
#include "api/video/video_codec_constants.h"
#include "api/video_codecs/video_encoder.h"
#include "livekit/video_encoder_factory.h"
#include "livekit/webrtc.h"
#include "modules/video_coding/include/video_codec_interface.h"
#include "modules/video_coding/include/video_error_codes.h"
#include "webrtc-sys/src/video_encoder_probe.rs.h"

namespace livekit_ffi {

namespace {

bool SameName(const std::string& a, const std::string& b) {
  return a.size() == b.size() &&
         std::equal(a.begin(), a.end(), b.begin(), [](char x, char y) {
           return std::tolower(static_cast<unsigned char>(x)) ==
                  std::tolower(static_cast<unsigned char>(y));
         });
}

// The same tag video_encoder_factory.cpp reads to pick a backend.
const char* BackendTag(VideoEncoderBackend backend) {
  switch (backend) {
    case VideoEncoderBackend::Software:
      return "software";
    case VideoEncoderBackend::Hardware:
      return "hardware";
    case VideoEncoderBackend::Nvenc:
      return "nvenc";
    case VideoEncoderBackend::Vaapi:
      return "vaapi";
    case VideoEncoderBackend::VideoToolbox:
      return "videotoolbox";
    case VideoEncoderBackend::PreEncoded:
      return "preencoded";
    case VideoEncoderBackend::Auto:
    default:
      return nullptr;
  }
}

class Collector : public webrtc::EncodedImageCallback {
 public:
  Result OnEncodedImage(const webrtc::EncodedImage& image,
                        const webrtc::CodecSpecificInfo* /*info*/) override {
    EncoderProbeFrame frame;
    auto index = frame_of_timestamp.find(image.RtpTimestamp());
    frame.frame_index =
        index == frame_of_timestamp.end() ? UINT32_MAX : index->second;
    frame.simulcast_index =
        static_cast<uint32_t>(image.SimulcastIndex().value_or(0));
    frame.width = image._encodedWidth;
    frame.height = image._encodedHeight;
    frame.keyframe =
        image.FrameType() == webrtc::VideoFrameType::kVideoFrameKey;
    frame.data.reserve(image.size());
    for (size_t i = 0; i < image.size(); ++i) {
      frame.data.push_back(image.data()[i]);
    }
    frames.push_back(std::move(frame));
    return Result(Result::OK);
  }

  // A dropped frame just doesn't appear in the output; the checks count them.
  void OnFrameDropped(uint32_t /*rtp_timestamp*/,
                      int /*spatial_id*/,
                      bool /*is_end_of_temporal_unit*/) override {}

  std::map<uint32_t, uint32_t> frame_of_timestamp;
  rust::Vec<EncoderProbeFrame> frames;
};

// Text-like detail over a moving gradient, different every frame.
webrtc::scoped_refptr<webrtc::I420Buffer> SyntheticFrame(int width,
                                                         int height,
                                                         uint32_t index) {
  auto buffer = webrtc::I420Buffer::Create(width, height);
  for (int y = 0; y < height; ++y) {
    uint8_t* row = buffer->MutableDataY() + y * buffer->StrideY();
    for (int x = 0; x < width; ++x) {
      int value = (x + y + static_cast<int>(index) * 4) & 0xff;
      // Glyph-sized blocks that scroll a little each frame.
      if (((x / 6 + y / 10 + static_cast<int>(index)) % 7) == 0 &&
          (y % 10) < 7) {
        value = 16;
      }
      row[x] = static_cast<uint8_t>(value);
    }
  }
  const int chroma_width = (width + 1) / 2;
  const int chroma_height = (height + 1) / 2;
  for (int y = 0; y < chroma_height; ++y) {
    uint8_t* u = buffer->MutableDataU() + y * buffer->StrideU();
    uint8_t* v = buffer->MutableDataV() + y * buffer->StrideV();
    for (int x = 0; x < chroma_width; ++x) {
      u[x] = static_cast<uint8_t>(96 + ((x + static_cast<int>(index)) & 63));
      v[x] = static_cast<uint8_t>(160 - ((y + static_cast<int>(index)) & 63));
    }
  }
  return buffer;
}

}  // namespace

EncoderProbeResult encode_probe(const EncoderProbeConfig& config) {
  return encode_probe_tapped(config, 0, {});
}

EncoderProbeResult encode_probe_tapped(
    const EncoderProbeConfig& config,
    uint64_t tap,
    rust::Slice<const uint32_t> inactive_layers) {
  // VideoCodec::simulcastStream holds kMaxSimulcastStreams entries and
  // stores sizes as uint16_t; the frame timestamps divide by the frame rate.
  if (config.layers.empty() ||
      config.layers.size() > static_cast<size_t>(webrtc::kMaxSimulcastStreams)) {
    throw std::runtime_error(std::to_string(config.layers.size()) +
                             " layers: 1 to " +
                             std::to_string(webrtc::kMaxSimulcastStreams) +
                             " are allowed");
  }
  for (size_t i = 0; i < config.layers.size(); ++i) {
    const EncoderProbeLayer& layer = config.layers[i];
    if (layer.width == 0 || layer.height == 0 || layer.width > 65535 ||
        layer.height > 65535) {
      throw std::runtime_error("layer " + std::to_string(i) +
                               ": each side must be 1 to 65535");
    }
    if (layer.max_framerate == 0) {
      throw std::runtime_error("layer " + std::to_string(i) + " has 0 fps");
    }
  }
  const std::string codec_name(config.codec);
  webrtc::VideoCodecType codec_type;
  if (SameName(codec_name, "H264")) {
    codec_type = webrtc::kVideoCodecH264;
  } else if (SameName(codec_name, "VP8")) {
    codec_type = webrtc::kVideoCodecVP8;
  } else {
    throw std::runtime_error("the probe encodes H264 or VP8, not " +
                             codec_name);
  }

  VideoEncoderFactory factory;
  // A real encoder for it with this backend, not just the pre-encoded
  // pass-through's entry, which every codec has.
  const auto producible = factory.BackendCodecs(config.backend);
  if (std::none_of(producible.begin(), producible.end(),
                   [&](const std::string& name) {
                     return SameName(name, codec_name);
                   })) {
    throw std::runtime_error("no " + codec_name + " encoder on this host");
  }
  std::optional<webrtc::SdpVideoFormat> format;
  for (const auto& supported : factory.GetSupportedFormats()) {
    if (SameName(supported.name, codec_name)) {
      format = supported;
      break;
    }
  }
  if (!format) {
    throw std::runtime_error("no " + codec_name + " encoder on this host");
  }
  if (const char* tag = BackendTag(config.backend)) {
    format->parameters["x-livekit-video-encoder-backend"] = tag;
  }
  if (tap != 0) {
    format->parameters["x-semaphore-encoder-tap"] = std::to_string(tap);
  }
  // What SDP negotiation would have produced, for a test that needs a level
  // other than the factory's 3.1.
  if (!config.profile_level_id.empty()) {
    format->parameters["profile-level-id"] =
        std::string(config.profile_level_id);
  }

  webrtc::Environment env = webrtc::CreateEnvironment();
  std::unique_ptr<webrtc::VideoEncoder> encoder = factory.Create(env, *format);
  if (!encoder) {
    throw std::runtime_error("the factory created no " + codec_name +
                             " encoder");
  }

  // The largest layer, at whichever end it is.
  const EncoderProbeLayer& top = *std::max_element(
      config.layers.begin(), config.layers.end(),
      [](const EncoderProbeLayer& a, const EncoderProbeLayer& b) {
        return static_cast<uint64_t>(a.width) * a.height <
               static_cast<uint64_t>(b.width) * b.height;
      });
  webrtc::VideoCodec codec;
  codec.codecType = codec_type;
  codec.width = static_cast<uint16_t>(top.width);
  codec.height = static_cast<uint16_t>(top.height);
  codec.maxFramerate = top.max_framerate;
  codec.mode = config.screenshare ? webrtc::VideoCodecMode::kScreensharing
                                  : webrtc::VideoCodecMode::kRealtimeVideo;
  codec.qpMax = codec_type == webrtc::kVideoCodecH264 ? 51 : 56;
  // One output per input: the checks count frames.
  codec.SetFrameDropEnabled(false);
  if (codec_type == webrtc::kVideoCodecVP8) {
    *codec.VP8() = webrtc::VideoEncoder::GetDefaultVp8Settings();
    codec.VP8()->numberOfTemporalLayers = 1;
  } else {
    codec.H264()->numberOfTemporalLayers = 1;
  }
  uint32_t total_kbps = 0;
  const size_t layer_count = config.layers.size();
  codec.numberOfSimulcastStreams =
      layer_count > 1 ? static_cast<unsigned char>(layer_count) : 0;
  for (size_t i = 0; i < layer_count; ++i) {
    const EncoderProbeLayer& layer = config.layers[i];
    const uint32_t kbps = layer.max_bitrate_bps / 1000;
    total_kbps += kbps;
    webrtc::SimulcastStream& stream = codec.simulcastStream[i];
    stream.width = static_cast<uint16_t>(layer.width);
    stream.height = static_cast<uint16_t>(layer.height);
    stream.maxFramerate = static_cast<float>(layer.max_framerate);
    stream.numberOfTemporalLayers = 1;
    stream.maxBitrate = kbps;
    stream.targetBitrate = kbps;
    stream.minBitrate = std::min<uint32_t>(kbps, 30);
    stream.qpMax = codec.qpMax;
    stream.active =
        std::find(inactive_layers.begin(), inactive_layers.end(), i) ==
        inactive_layers.end();
  }
  codec.startBitrate = total_kbps;
  codec.maxBitrate = total_kbps;
  codec.minBitrate = 30;

  Collector collector;
  encoder->RegisterEncodeCompleteCallback(&collector);
  const webrtc::VideoEncoder::Settings settings(
      webrtc::VideoEncoder::Capabilities(/*loss_notification=*/false),
      /*number_of_cores=*/4, /*max_payload_size=*/1200);
  const int32_t init = encoder->InitEncode(&codec, settings);
  if (init != WEBRTC_VIDEO_CODEC_OK) {
    throw std::runtime_error("InitEncode failed with " + std::to_string(init));
  }

  webrtc::VideoBitrateAllocation allocation;
  for (size_t i = 0; i < layer_count; ++i) {
    if (codec.numberOfSimulcastStreams == 0 || codec.simulcastStream[i].active) {
      allocation.SetBitrate(i, 0, config.layers[i].max_bitrate_bps);
    }
  }
  encoder->SetRates(webrtc::VideoEncoder::RateControlParameters(
      allocation, static_cast<double>(top.max_framerate)));

  const std::vector<uint32_t> requests(config.keyframe_requests.begin(),
                                       config.keyframe_requests.end());
  for (uint32_t i = 0; i < config.frames; ++i) {
    const uint32_t rtp_timestamp = 90000 / top.max_framerate * i + 1000;
    collector.frame_of_timestamp[rtp_timestamp] = i;
    webrtc::VideoFrame frame =
        webrtc::VideoFrame::Builder()
            .set_video_frame_buffer(SyntheticFrame(top.width, top.height, i))
            .set_rtp_timestamp(rtp_timestamp)
            .set_timestamp_us(static_cast<int64_t>(i) * 1000000 /
                                  top.max_framerate +
                              1000000)
            .build();
    const bool key =
        i == 0 || std::find(requests.begin(), requests.end(), i) != requests.end();
    std::vector<webrtc::VideoFrameType> types(
        layer_count, key ? webrtc::VideoFrameType::kVideoFrameKey
                         : webrtc::VideoFrameType::kVideoFrameDelta);
    const int32_t result = encoder->Encode(frame, &types);
    if (result != WEBRTC_VIDEO_CODEC_OK) {
      encoder->Release();
      throw std::runtime_error("Encode failed with " + std::to_string(result) +
                               " at frame " + std::to_string(i));
    }
  }

  EncoderProbeResult out;
  out.implementation = rust::String(encoder->GetEncoderInfo().implementation_name);
  encoder->Release();
  out.frames = std::move(collector.frames);
  return out;
}

}  // namespace livekit_ffi
