// Semaphore patch: see openh264_encoder.h. Adapted from libwebrtc's
// modules/video_coding/codecs/h264/h264_encoder_impl.cc (BSD licence), with
// the library's functions taken from the runtime-loaded binary and simulcast
// left to the SimulcastEncoderAdapter.

#include "openh264_encoder.h"

#include <algorithm>
#include <cstdint>
#include <cstring>
#include <limits>
#include <optional>
#include <string>

#include "api/scoped_refptr.h"
#include "api/video/encoded_image.h"
#include "api/video/video_codec_type.h"
#include "api/video/video_frame.h"
#include "api/video/video_frame_buffer.h"
#include "api/video/video_frame_type.h"
#include "api/video_codecs/h264_profile_level_id.h"
#include "api/video_codecs/video_codec.h"
#include "common_video/h264/h264_bitstream_parser.h"
#include "modules/video_coding/codecs/h264/include/h264_globals.h"
#include "modules/video_coding/codecs/interface/common_constants.h"
#include "modules/video_coding/include/video_codec_interface.h"
#include "modules/video_coding/include/video_error_codes.h"
#include "livekit/h264_level.h"
#include "openh264_library.h"
#include "rtc_base/logging.h"

namespace livekit_ffi {

namespace {

// libwebrtc's own thresholds for OpenH264, for the quality scaler.
constexpr int kLowH264QpThreshold = 24;
constexpr int kHighH264QpThreshold = 37;

constexpr uint8_t kNaluTypeSps = 7;
constexpr uint8_t kProfileBaseline = 66;
constexpr uint8_t kConstraintSet1Flag = 0x40;
// Semaphore patch: OpenH264 2.7's ELevelIdc stops at 5.2, so that is the
// highest level its SPS can say.
constexpr uint32_t kMaxLevelIdc = 52;

// Marks each Baseline SPS as Constrained Baseline (constraint_set1_flag), which
// is what the SDP's 42e0 promises. OpenH264's Baseline output never uses FMO,
// ASO or redundant slices, so the stream already meets those constraints; only
// the flag can be missing. Setting a bit in a non-zero byte cannot create an
// emulation-prevention sequence.
void MarkConstrainedBaseline(uint8_t* data, size_t size) {
  for (size_t i = 0; i + 6 < size; ++i) {
    if (data[i] != 0 || data[i + 1] != 0 || data[i + 2] != 1) {
      continue;
    }
    const size_t header = i + 3;
    if ((data[header] & 0x1f) == kNaluTypeSps &&
        data[header + 1] == kProfileBaseline) {
      data[header + 2] |= kConstraintSet1Flag;
    }
    i = header;
  }
}

class OpenH264Encoder final : public webrtc::VideoEncoder {
 public:
  OpenH264Encoder(const OpenH264Api* api, const webrtc::SdpVideoFormat& format)
      : api_(api) {
    const auto level = format.parameters.find("profile-level-id");
    if (level != format.parameters.end()) {
      const std::optional<webrtc::H264ProfileLevelId> profile_level_id =
          webrtc::ParseH264ProfileLevelId(level->second.c_str());
      if (profile_level_id.has_value()) {
        negotiated_level_idc_ =
            livekit_ffi::h264_level_idc(profile_level_id->level);
      }
    }
  }
  ~OpenH264Encoder() override { Release(); }

  int32_t InitEncode(const webrtc::VideoCodec* codec,
                     const webrtc::VideoEncoder::Settings& settings) override {
    if (!codec || codec->codecType != webrtc::kVideoCodecH264 ||
        codec->maxFramerate == 0 || codec->width < 1 || codec->height < 1) {
      return WEBRTC_VIDEO_CODEC_ERR_PARAMETER;
    }
    // One stream each: the SimulcastEncoderAdapter splits layers, since
    // GetEncoderInfo() reports no simulcast support.
    if (codec->numberOfSimulcastStreams > 1) {
      return WEBRTC_VIDEO_CODEC_ERR_SIMULCAST_PARAMETERS_NOT_SUPPORTED;
    }
    Release();

    ISVCEncoder* encoder = nullptr;
    if (api_->create_encoder(&encoder) != 0 || !encoder) {
      RTC_LOG(LS_ERROR) << "OpenH264: WelsCreateSVCEncoder failed";
      return WEBRTC_VIDEO_CODEC_ERROR;
    }
    encoder_ = encoder;
    codec_ = *codec;
    // I420 is 4:2:0: OpenH264's SPS can only express an even frame size (its
    // cropping is in units of two luma samples). libwebrtc aligns every
    // simulcast layer through GetEncoderInfo; a frame that is still odd here
    // (a 1920x804 share's quarter layer, 480x201) is encoded cropped to the
    // largest even size rather than failing the whole H.264 send.
    width_ = codec->width & ~1;
    height_ = codec->height & ~1;
    if (width_ < 1 || height_ < 1) {
      Release();
      return WEBRTC_VIDEO_CODEC_ERR_PARAMETER;
    }
    framerate_ = static_cast<float>(codec->maxFramerate);
    target_bps_ = codec->startBitrate * 1000;

    SEncParamExt params;
    encoder_->GetDefaultParams(&params);
    // Screen-content mode only for content marked as such: it is several
    // times slower per frame, which motion at 30/60 fps can't afford.
    params.iUsageType = codec->mode == webrtc::VideoCodecMode::kScreensharing
                            ? SCREEN_CONTENT_REAL_TIME
                            : CAMERA_VIDEO_REAL_TIME;
    params.iPicWidth = width_;
    params.iPicHeight = height_;
    params.iTargetBitrate = static_cast<int>(target_bps_);
    // WebRTC's max bitrate isn't OpenH264's iMaxBitrate (crbug.com/webrtc/11543).
    params.iMaxBitrate = UNSPECIFIED_BIT_RATE;
    params.iRCMode = RC_BITRATE_MODE;
    params.fMaxFrameRate = framerate_;
    params.bEnableFrameSkip = codec->GetFrameDropEnabled();
    // 0: an IDR on the first frame only; the rest come from keyframe requests.
    // Scene-change detection would add its own IDRs (a window switch, a
    // scroll), each one costing a keyframe's bitrate; the receivers ask when
    // they need one.
    params.uiIntraPeriod = 0;
    params.bEnableSceneChangeDetect = false;
    // SPS and PPS id 0 throughout, so a recording's parameter sets only
    // change when the stream really does.
    params.eSpsPpsIdStrategy = CONSTANT_ID;
    params.uiMaxNalSize = 0;
    params.iMultipleThreadIdc = 1;
    params.iTemporalLayerNum = 1;
    params.iSpatialLayerNum = 1;
    SSpatialLayerConfig& layer = params.sSpatialLayers[0];
    layer.iVideoWidth = width_;
    layer.iVideoHeight = height_;
    layer.fFrameRate = framerate_;
    layer.iSpatialBitrate = params.iTargetBitrate;
    layer.iMaxSpatialBitrate = params.iMaxBitrate;
    layer.uiProfileIdc = PRO_BASELINE;
    // Semaphore patch: a level high enough for these frames, whatever the SDP
    // negotiated: an SPS at 3.1 (or without a level) for 3440x1440 at 60 fps
    // claims less than the stream is, and some receivers check.
    layer.uiLevelIdc = static_cast<ELevelIdc>(
        livekit_ffi::h264_encoder_level_idc(
            negotiated_level_idc_, width_, height_, codec->maxFramerate,
            target_bps_, kMaxLevelIdc));
    // packetization-mode 1, one slice per frame.
    layer.sSliceArgument.uiSliceMode = SM_FIXEDSLCNUM_SLICE;
    layer.sSliceArgument.uiSliceNum = 1;

    if (encoder_->InitializeExt(&params) != 0) {
      RTC_LOG(LS_ERROR) << "OpenH264: InitializeExt failed for " << width_
                        << "x" << height_;
      Release();
      return WEBRTC_VIDEO_CODEC_ERROR;
    }
    int video_format = videoFormatI420;
    encoder_->SetOption(ENCODER_OPTION_DATAFORMAT, &video_format);

    sending_ = target_bps_ > 0;
    key_frame_pending_ = true;
    RTC_LOG(LS_INFO) << "OpenH264 " << api_->version << " encoder: " << width_
                     << "x" << height_ << " at " << framerate_ << " fps, "
                     << (params.iUsageType == SCREEN_CONTENT_REAL_TIME
                             ? "screen content"
                             : "camera")
                     << " mode";
    return WEBRTC_VIDEO_CODEC_OK;
  }

  int32_t Release() override {
    if (encoder_) {
      encoder_->Uninitialize();
      api_->destroy_encoder(encoder_);
      encoder_ = nullptr;
    }
    return WEBRTC_VIDEO_CODEC_OK;
  }

  int32_t RegisterEncodeCompleteCallback(
      webrtc::EncodedImageCallback* callback) override {
    callback_ = callback;
    return WEBRTC_VIDEO_CODEC_OK;
  }

  void SetRates(const RateControlParameters& parameters) override {
    if (!encoder_) {
      RTC_LOG(LS_WARNING) << "OpenH264: SetRates() while uninitialized";
      return;
    }
    if (parameters.framerate_fps < 1.0) {
      return;
    }
    const uint32_t bps = parameters.bitrate.get_sum_bps();
    if (bps == 0) {
      // Paused (dynacast, or no one subscribed to this layer).
      sending_ = false;
      return;
    }
    if (!sending_) {
      // A layer that resumes starts with a keyframe.
      key_frame_pending_ = true;
      sending_ = true;
    }
    target_bps_ = bps;
    framerate_ = static_cast<float>(parameters.framerate_fps);
    SBitrateInfo bitrate;
    std::memset(&bitrate, 0, sizeof(bitrate));
    bitrate.iLayer = SPATIAL_LAYER_ALL;
    bitrate.iBitrate = static_cast<int>(
        std::min<uint32_t>(bps, std::numeric_limits<int>::max()));
    encoder_->SetOption(ENCODER_OPTION_BITRATE, &bitrate);
    encoder_->SetOption(ENCODER_OPTION_FRAME_RATE, &framerate_);
  }

  int32_t Encode(const webrtc::VideoFrame& frame,
                 const std::vector<webrtc::VideoFrameType>* frame_types) override {
    if (!encoder_ || !callback_) {
      return WEBRTC_VIDEO_CODEC_UNINITIALIZED;
    }
    if (!sending_) {
      return WEBRTC_VIDEO_CODEC_OK;
    }
    webrtc::VideoFrameType requested = webrtc::VideoFrameType::kVideoFrameDelta;
    if (frame_types && !frame_types->empty()) {
      requested = (*frame_types)[0];
    }
    if (requested == webrtc::VideoFrameType::kEmptyFrame) {
      return WEBRTC_VIDEO_CODEC_OK;
    }

    webrtc::scoped_refptr<webrtc::I420BufferInterface> buffer =
        frame.video_frame_buffer()->ToI420();
    if (!buffer) {
      RTC_LOG(LS_ERROR) << "OpenH264: can't convert the frame to I420";
      return WEBRTC_VIDEO_CODEC_ENCODER_FAILURE;
    }
    // A frame may be a pixel larger than the encoder's even size, when an odd
    // source was cropped; the source picture below reads only width_ x height_.
    if (buffer->width() < width_ || buffer->height() < height_) {
      RTC_LOG(LS_ERROR) << "OpenH264: frame is " << buffer->width() << "x"
                        << buffer->height() << ", encoder " << width_ << "x"
                        << height_;
      return WEBRTC_VIDEO_CODEC_ENCODER_FAILURE;
    }
    if (buffer->StrideU() != buffer->StrideV()) {
      RTC_LOG(LS_ERROR) << "OpenH264 needs equal U and V strides";
      return WEBRTC_VIDEO_CODEC_ENCODER_FAILURE;
    }

    SSourcePicture picture;
    std::memset(&picture, 0, sizeof(picture));
    picture.iPicWidth = width_;
    picture.iPicHeight = height_;
    picture.iColorFormat = videoFormatI420;
    picture.uiTimeStamp = frame.ntp_time_ms() > 0 ? frame.ntp_time_ms()
                                                  : frame.timestamp_us() / 1000;
    picture.iStride[0] = buffer->StrideY();
    picture.iStride[1] = buffer->StrideU();
    picture.iStride[2] = buffer->StrideV();
    picture.pData[0] = const_cast<uint8_t*>(buffer->DataY());
    picture.pData[1] = const_cast<uint8_t*>(buffer->DataU());
    picture.pData[2] = const_cast<uint8_t*>(buffer->DataV());

    if (key_frame_pending_ ||
        requested == webrtc::VideoFrameType::kVideoFrameKey) {
      // ForceIntraFrame(true) makes the next frame an IDR with SPS and PPS.
      encoder_->ForceIntraFrame(true);
      key_frame_pending_ = false;
    }

    SFrameBSInfo info;
    std::memset(&info, 0, sizeof(info));
    const int result = encoder_->EncodeFrame(&picture, &info);
    if (result != 0) {
      RTC_LOG(LS_ERROR) << "OpenH264: EncodeFrame returned " << result;
      return WEBRTC_VIDEO_CODEC_ERROR;
    }

    size_t size = 0;
    for (int l = 0; l < info.iLayerNum; ++l) {
      const SLayerBSInfo& layer = info.sLayerInfo[l];
      for (int n = 0; n < layer.iNalCount; ++n) {
        size += static_cast<size_t>(layer.pNalLengthInByte[n]);
      }
    }
    if (info.eFrameType == videoFrameTypeSkip || size == 0) {
      // Rate control skipped it.
      callback_->OnFrameDropped(frame.rtp_timestamp(), 0, true);
      return WEBRTC_VIDEO_CODEC_OK;
    }

    auto data = webrtc::EncodedImageBuffer::Create(size);
    size_t offset = 0;
    for (int l = 0; l < info.iLayerNum; ++l) {
      const SLayerBSInfo& layer = info.sLayerInfo[l];
      size_t layer_size = 0;
      for (int n = 0; n < layer.iNalCount; ++n) {
        layer_size += static_cast<size_t>(layer.pNalLengthInByte[n]);
      }
      std::memcpy(data->data() + offset, layer.pBsBuf, layer_size);
      offset += layer_size;
    }
    MarkConstrainedBaseline(data->data(), data->size());

    const bool is_key = info.eFrameType == videoFrameTypeIDR;
    webrtc::EncodedImage image;
    image.SetEncodedData(data);
    image._encodedWidth = width_;
    image._encodedHeight = height_;
    image.SetRtpTimestamp(frame.rtp_timestamp());
    image.SetColorSpace(frame.color_space());
    image.capture_time_ms_ = frame.render_time_ms();
    image.set_frame_type(is_key ? webrtc::VideoFrameType::kVideoFrameKey
                                : webrtc::VideoFrameType::kVideoFrameDelta);
    image.SetSimulcastIndex(0);
    image.set_end_of_temporal_unit(true);
    parser_.ParseBitstream(image);
    image.qp_ = parser_.GetLastSliceQp().value_or(-1);

    webrtc::CodecSpecificInfo specific;
    specific.codecType = webrtc::kVideoCodecH264;
    specific.codecSpecific.H264.packetization_mode =
        webrtc::H264PacketizationMode::NonInterleaved;
    specific.codecSpecific.H264.temporal_idx = webrtc::kNoTemporalIdx;
    specific.codecSpecific.H264.idr_frame = is_key;
    specific.codecSpecific.H264.base_layer_sync = false;
    callback_->OnEncodedImage(image, &specific);
    return WEBRTC_VIDEO_CODEC_OK;
  }

  EncoderInfo GetEncoderInfo() const override {
    EncoderInfo info;
    info.supports_native_handle = false;
    info.implementation_name = "OpenH264";
    info.scaling_settings =
        ScalingSettings(kLowH264QpThreshold, kHighH264QpThreshold);
    // I420 is 4:2:0: an odd layer size fails the encoder, which is how an
    // ultrawide share's quarter layer (480x201) used to kill H.264.
    info.requested_resolution_alignment = 2;
    info.apply_alignment_to_all_simulcast_layers = true;
    info.is_hardware_accelerated = false;
    info.supports_simulcast = false;
    info.preferred_pixel_formats = {webrtc::VideoFrameBuffer::Type::kI420};
    return info;
  }

 private:
  const OpenH264Api* api_;
  ISVCEncoder* encoder_ = nullptr;
  webrtc::EncodedImageCallback* callback_ = nullptr;
  webrtc::VideoCodec codec_;
  webrtc::H264BitstreamParser parser_;
  int width_ = 0;
  int height_ = 0;
  float framerate_ = 0;
  uint32_t target_bps_ = 0;
  uint32_t negotiated_level_idc_ = 0;
  bool sending_ = false;
  bool key_frame_pending_ = true;
};

}  // namespace

webrtc::SdpVideoFormat OpenH264Format() {
  return webrtc::SdpVideoFormat("H264", {{"profile-level-id", "42e01f"},
                                         {"level-asymmetry-allowed", "1"},
                                         {"packetization-mode", "1"}});
}

std::vector<webrtc::SdpVideoFormat> OpenH264EncoderFactory::GetSupportedFormats()
    const {
  if (!LoadedOpenH264()) {
    return {};
  }
  return {OpenH264Format()};
}

std::unique_ptr<webrtc::VideoEncoder> OpenH264EncoderFactory::Create(
    const webrtc::Environment& /*env*/,
    const webrtc::SdpVideoFormat& format) {
  const OpenH264Api* api = LoadedOpenH264();
  if (!api || !format.IsSameCodec(OpenH264Format())) {
    return nullptr;
  }
  return std::make_unique<OpenH264Encoder>(api, format);
}

}  // namespace livekit_ffi
