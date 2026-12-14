// Semaphore patch: see mediafoundation_h264_encoder.h.

#include "mediafoundation_h264_encoder.h"

#include <algorithm>
#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "api/video/video_codec_constants.h"
#include "api/video_codecs/h264_profile_level_id.h"
#include "api/video_codecs/scalability_mode.h"
#include "common_video/libyuv/include/webrtc_libyuv.h"
#include "livekit/diagnostics.h"
#include "livekit/h264_level.h"
#include "mediafoundation_common.h"
#include "modules/video_coding/include/video_error_codes.h"
#include "modules/video_coding/utility/simulcast_rate_allocator.h"
#include "rtc_base/checks.h"
#include "rtc_base/logging.h"
#include "rtc_base/time_utils.h"
#include "third_party/libyuv/include/libyuv/convert.h"

namespace webrtc {

namespace {

// One entry per submitted frame not yet output. Low-latency mode keeps this
// tiny; an encoder that ignores it (multi-frame encoding) may hold a dozen
// pictures, and losing a timestamp would mislabel the frames after it.
constexpr size_t kMaxPendingFrames = 32;
constexpr size_t kInputBufferCount = 3;
// MF_E_TRANSFORM_STREAM_CHANGE is handled by re-reading and setting the output
// type; a well-behaved MFT does that once, at the first picture.
constexpr int kMaxStreamChanges = 3;
// A per-frame ProcessInput may make at most one output; this bounds the drain
// of an MFT that holds several pictures back.
constexpr size_t kMaxOutputsPerCall = 64;
// How long a frame waits for an asynchronous MFT's first event. An encoder may
// legitimately hold the picture back for a later frame, so no output is not an
// error and the wait is short.
constexpr uint32_t kOutputWaitMs = 5;

VARIANT Uint32Variant(uint32_t value) {
  VARIANT variant;
  VariantInit(&variant);
  variant.vt = VT_UI4;
  variant.ulVal = value;
  return variant;
}

VARIANT RatioVariant(uint32_t numerator, uint32_t denominator) {
  VARIANT variant;
  VariantInit(&variant);
  variant.vt = VT_UI8;
  variant.ullVal = (static_cast<ULONGLONG>(numerator) << 32) | denominator;
  return variant;
}

struct NalUnit {
  size_t start_code = 0;
  size_t payload = 0;
  size_t end = 0;
  int type = 0;
};

std::vector<NalUnit> NalUnits(const uint8_t* data, size_t size) {
  std::vector<size_t> starts;
  for (size_t i = 0; i + 3 <= size; ++i) {
    if (data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1) {
      starts.push_back(i);
      i += 2;
    }
  }
  std::vector<NalUnit> units;
  units.reserve(starts.size());
  for (size_t i = 0; i < starts.size(); ++i) {
    NalUnit unit;
    unit.start_code = starts[i];
    unit.payload = starts[i] + 3;
    unit.end = i + 1 < starts.size() ? starts[i + 1] : size;
    if (unit.payload < unit.end) {
      unit.type = data[unit.payload] & 0x1f;
    }
    units.push_back(unit);
  }
  return units;
}

/// Baseline's SPS says profile_idc 66 but not the constrained bit: the encoder
/// may have chosen Baseline rather than Constrained Baseline. Everything
/// constrained baseline forbids (B frames, CABAC, interlacing) is off, so the
/// bit is true and the SDP's 42e01f matches the stream.
void PatchConstrainedBaselineSps(uint8_t* data, size_t size) {
  for (const NalUnit& unit : NalUnits(data, size)) {
    if (unit.type != 7 || unit.payload + 3 > unit.end) {
      continue;
    }
    uint8_t* sps = data + unit.payload + 1;
    if (sps[0] != 66) {
      continue;
    }
    // constraint_set0..5 + reserved_zero_2bits
    if ((sps[1] & 0x03) == 0 && (sps[1] & 0x40) == 0) {
      sps[1] |= 0x40;
    }
  }
}

}  // namespace

MediaFoundationH264Encoder::MediaFoundationH264Encoder(
    const webrtc::Environment& env,
    const SdpVideoFormat& format)
    : env_(env),
      packetization_mode_(
          H264EncoderSettings::Parse(format).packetization_mode) {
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

MediaFoundationH264Encoder::~MediaFoundationH264Encoder() {
  Release();
}

int32_t MediaFoundationH264Encoder::InitEncode(
    const VideoCodec* inst,
    const VideoEncoder::Settings& settings) {
  (void)settings;
  // A fresh encoder starts with a clean diagnostic slate; a failure from the
  // previous session must not be mistaken for this one's.
  livekit_ffi::mediafoundation::ClearLastError();
  if (!inst || inst->codecType != kVideoCodecH264) {
    Failed("InitEncode: not an H.264 codec (no HRESULT)");
    return WEBRTC_VIDEO_CODEC_ERR_PARAMETER;
  }
  if (inst->maxFramerate == 0) {
    Failed("InitEncode: 0 fps (no HRESULT)");
    return WEBRTC_VIDEO_CODEC_ERR_PARAMETER;
  }
  if (inst->width < 2 || inst->height < 2) {
    Failed("InitEncode: " + std::to_string(inst->width) + "x" +
           std::to_string(inst->height) + " (no HRESULT)");
    return WEBRTC_VIDEO_CODEC_ERR_PARAMETER;
  }

  if (Release() != WEBRTC_VIDEO_CODEC_OK) {
    return WEBRTC_VIDEO_CODEC_ERROR;
  }

  codec_ = *inst;
  // A 4:2:0 frame (NV12 or I420) has no whole chroma sample in an odd last row
  // or column, and Microsoft's H.264 MFT rejects an odd media type. GetEncoderInfo
  // makes libwebrtc align every simulcast layer to an even size; a frame that is
  // still odd here is encoded cropped, never rejected. 1920x804 shares give
  // layers like 480x201, which used to fail the whole H.264 send and switch the
  // share to VP8 behind the SFU's back.
  codec_.width = static_cast<uint16_t>(inst->width & ~1);
  codec_.height = static_cast<uint16_t>(inst->height & ~1);
  if (codec_.numberOfSimulcastStreams == 0) {
    codec_.simulcastStream[0].width = codec_.width;
    codec_.simulcastStream[0].height = codec_.height;
  }

  const size_t new_capacity =
      CalcBufferSize(VideoType::kI420, codec_.width, codec_.height);
  encoded_image_.SetEncodedData(EncodedImageBuffer::Create(new_capacity));
  encoded_image_._encodedWidth = codec_.width;
  encoded_image_._encodedHeight = codec_.height;
  encoded_image_.set_size(0);

  configuration_.sending = false;
  configuration_.frame_dropping_on = codec_.GetFrameDropEnabled();
  configuration_.width = codec_.width;
  configuration_.height = codec_.height;
  configuration_.max_frame_rate = codec_.maxFramerate;
  configuration_.target_bps = codec_.startBitrate * 1000;
  // Semaphore patch: the output media type names a level high enough for these
  // frames, whatever the SDP negotiated; the MFT's own choice is not asked for.
  level_idc_ = livekit_ffi::h264_encoder_level_idc(
      negotiated_level_idc_, codec_.width, codec_.height, codec_.maxFramerate,
      configuration_.target_bps, /*max_level_idc=*/0);

  // Media Foundation needs COM on the thread that owns the MFT. WebRTC's
  // encoder queue is one thread, so initialize here and undo it in Release.
  const HRESULT com = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
  if (SUCCEEDED(com)) {
    com_initialized_ = true;
    com_should_uninitialize_ = true;
    com_thread_ = GetCurrentThreadId();
  } else if (com == RPC_E_CHANGED_MODE) {
    // Already in an apartment (a test harness, a UI thread): usable as is.
    com_initialized_ = true;
  } else {
    Failed("CoInitializeEx(COINIT_MULTITHREADED)", com);
    return WEBRTC_VIDEO_CODEC_ERROR;
  }

  if (!livekit_ffi::mediafoundation::EnsureStarted()) {
    Failed("MFStartup", livekit_ffi::mediafoundation::StartupResult());
    return WEBRTC_VIDEO_CODEC_ERROR;
  }

  std::string error;
  if (!InitializeTransform(codec_, &error)) {
    Failed(error);
    Release();
    return WEBRTC_VIDEO_CODEC_ERROR;
  }

  SimulcastRateAllocator init_allocator(env_, codec_);
  VideoBitrateAllocation allocation =
      init_allocator.Allocate(VideoBitrateAllocationParameters(
          DataRate::KilobitsPerSec(codec_.startBitrate), codec_.maxFramerate));
  SetRates(RateControlParameters(allocation, codec_.maxFramerate));

  RTC_LOG(LS_INFO) << "Media Foundation H.264 encoder: " << mft_name_
                   << (hardware_ ? " (hardware)" : " (software)")
                   << (input_is_nv12_ ? ", NV12" : ", I420");
  return WEBRTC_VIDEO_CODEC_OK;
}

bool MediaFoundationH264Encoder::InitializeTransform(const VideoCodec& codec,
                                                     std::string* error) {
  return TryInitialize(codec, /*include_hardware=*/true, error);
}

bool MediaFoundationH264Encoder::TryInitialize(const VideoCodec& codec,
                                               bool include_hardware,
                                               std::string* error) {
  std::string report;
  for (const auto& choice : livekit_ffi::mediafoundation::Choices()) {
    if (!include_hardware && choice.hardware) {
      continue;
    }
    std::string candidate_error;
    if (TryCandidate(choice, codec, &candidate_error)) {
      livekit_ffi::EncoderDiagnostic(
          hardware_
              ? "Media Foundation: encoding with " +
                    livekit_ffi::mediafoundation::DescribeChoice(choice)
              : std::string("Media Foundation: encoding with the software MFT"));
      return true;
    }
    // A pick from the Video encoder setting that fails is one line the app
    // shows as its fallback, then the automatic order carries on.
    if (livekit_ffi::mediafoundation::IsPreferredChoice(choice)) {
      std::string reason = candidate_error;
      for (char& c : reason) {
        if (c == '\n' || c == '\r') {
          c = ' ';
        }
      }
      livekit_ffi::EncoderDiagnostic(
          "video encoder: chosen \"" +
          livekit_ffi::mediafoundation::PreferredLabel() + "\" failed (" +
          reason + "); using automatic");
    }
    // Name the MFT and the adapter it was tried on, then move to the next one:
    // the GPU MFT that failed may be on a different adapter than the one its
    // D3D11 device was made for, or simply unusable on this machine.
    const std::string line =
        livekit_ffi::mediafoundation::DescribeChoice(choice) + ": " +
        candidate_error;
    livekit_ffi::EncoderDiagnostic("Media Foundation: " + line);
    RTC_LOG(LS_WARNING) << "Media Foundation: " << line;
    report += line + "\n";
    ResetPipeline();
  }
  if (report.empty()) {
    *error = include_hardware ? "no H.264 encoder MFT to try"
                              : "no software H.264 encoder MFT to try";
  } else {
    *error = report;
  }
  return false;
}

bool MediaFoundationH264Encoder::TryCandidate(
    const livekit_ffi::mediafoundation::EncoderChoice& choice,
    const VideoCodec& codec,
    std::string* error) {
  if (!livekit_ffi::mediafoundation::ActivateChoice(choice, &transform_,
                                                    error)) {
    return false;
  }
  hardware_ = choice.hardware;
  mft_name_ = choice.name;

  if (!livekit_ffi::mediafoundation::IsAsyncAndUnlock(transform_.Get(), &async_,
                                                      error)) {
    return false;
  }
  if (async_) {
    transform_.As(&events_);
    if (!events_) {
      *error =
          "the asynchronous MFT has no IMFMediaEventGenerator (no HRESULT)";
      return false;
    }
  }

  if (hardware_) {
    // The device has to be on the MFT's own adapter. Creating it on D3D11's
    // default adapter (the discrete GPU) while the MFT belongs to the
    // integrated one made MFT_MESSAGE_SET_D3D_MANAGER fail with E_INVALIDARG.
    const LUID* adapter_luid =
        choice.has_adapter_luid ? &choice.adapter_luid : nullptr;
    if (!livekit_ffi::mediafoundation::CreateD3dDevice(
            adapter_luid, &d3d_device_, &d3d_context_, &device_manager_,
            error)) {
      return false;
    }
    const HRESULT d3d_hr = transform_->ProcessMessage(
        MFT_MESSAGE_SET_D3D_MANAGER,
        reinterpret_cast<ULONG_PTR>(device_manager_.Get()));
    if (FAILED(d3d_hr)) {
      *error = "MFT_MESSAGE_SET_D3D_MANAGER failed: " +
               livekit_ffi::mediafoundation::HresultText(d3d_hr);
      return false;
    }
    d3d_ = true;
  }

  if (!livekit_ffi::mediafoundation::ConfigureEncoder(
          transform_.Get(), codec.width, codec.height, codec.maxFramerate,
          codec.startBitrate * 1000, d3d_, level_idc_, error)) {
    return false;
  }

  // What the MFT chose: NV12 unless ConfigureEncoder fell back to I420/IYUV.
  Microsoft::WRL::ComPtr<IMFMediaType> input_type;
  HRESULT hr = transform_->GetInputCurrentType(0, input_type.GetAddressOf());
  if (FAILED(hr) || !input_type) {
    *error = "GetInputCurrentType failed: " +
             livekit_ffi::mediafoundation::HresultText(hr);
    return false;
  }
  GUID subtype = {};
  hr = input_type->GetGUID(MF_MT_SUBTYPE, &subtype);
  if (FAILED(hr)) {
    *error = "MF_MT_SUBTYPE of the input type failed: " +
             livekit_ffi::mediafoundation::HresultText(hr);
    return false;
  }
  input_is_nv12_ = IsEqualGUID(subtype, MFVideoFormat_NV12) != FALSE;
  if (!input_is_nv12_ && !IsEqualGUID(subtype, MFVideoFormat_I420) &&
      !IsEqualGUID(subtype, MFVideoFormat_IYUV)) {
    *error =
        "the MFT chose an input subtype this encoder cannot feed (no HRESULT)";
    return false;
  }

  MFT_OUTPUT_STREAM_INFO output_info = {};
  hr = transform_->GetOutputStreamInfo(0, &output_info);
  if (FAILED(hr)) {
    *error = "GetOutputStreamInfo failed: " +
             livekit_ffi::mediafoundation::HresultText(hr);
    return false;
  }
  output_buffer_size_ =
      output_info.cbSize ? output_info.cbSize : 4u * 1024u * 1024u;

  MFT_INPUT_STREAM_INFO input_info = {};
  hr = transform_->GetInputStreamInfo(0, &input_info);
  if (FAILED(hr)) {
    *error = "GetInputStreamInfo failed: " +
             livekit_ffi::mediafoundation::HresultText(hr);
    return false;
  }
  const size_t frame_size =
      static_cast<size_t>(codec.width) * codec.height * 3 / 2;
  input_buffer_size_ = std::max<size_t>(input_info.cbSize, frame_size);
  // MFCreateAlignedMemoryBuffer wants the alignment minus one; Media
  // Foundation recommends 16 even when the MFT asks for less.
  const DWORD input_alignment = std::max<DWORD>(input_info.cbAlignment, 16) - 1;

  if (d3d_) {
    D3D11_TEXTURE2D_DESC desc = {};
    desc.Width = codec.width;
    desc.Height = codec.height;
    desc.MipLevels = 1;
    desc.ArraySize = 1;
    desc.Format = DXGI_FORMAT_NV12;
    desc.SampleDesc.Count = 1;
    desc.Usage = D3D11_USAGE_DEFAULT;
    desc.BindFlags = D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE;
    for (size_t i = 0; i < kInputBufferCount; ++i) {
      Microsoft::WRL::ComPtr<ID3D11Texture2D> texture;
      hr = d3d_device_->CreateTexture2D(&desc, nullptr,
                                        texture.ReleaseAndGetAddressOf());
      if (FAILED(hr) || !texture) {
        *error = "CreateTexture2D(NV12) failed: " +
                 livekit_ffi::mediafoundation::HresultText(hr);
        return false;
      }
      d3d_textures_.push_back(std::move(texture));
    }
    nv12_.resize(frame_size);
  } else {
    for (size_t i = 0; i < kInputBufferCount; ++i) {
      Microsoft::WRL::ComPtr<IMFMediaBuffer> buffer;
      hr = MFCreateAlignedMemoryBuffer(static_cast<DWORD>(input_buffer_size_),
                                       input_alignment,
                                       buffer.ReleaseAndGetAddressOf());
      if (FAILED(hr) || !buffer) {
        *error = "MFCreateAlignedMemoryBuffer(" +
                 std::to_string(input_buffer_size_) +
                 ") failed: " + livekit_ffi::mediafoundation::HresultText(hr);
        return false;
      }
      memory_buffers_.push_back(std::move(buffer));
    }
  }

  // A fresh MFT starts from a clean stream state; BEGIN_STREAMING and
  // START_OF_STREAM are required. No FLUSH: a newly activated MFT has no stream
  // state to clear, and Microsoft's software MFT answers E_FAIL to
  // MFT_MESSAGE_COMMAND_FLUSH before it is streaming.
  hr = transform_->ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
  if (FAILED(hr)) {
    *error = "MFT_MESSAGE_NOTIFY_BEGIN_STREAMING failed: " +
             livekit_ffi::mediafoundation::HresultText(hr);
    return false;
  }
  hr = transform_->ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
  if (FAILED(hr)) {
    *error = "MFT_MESSAGE_NOTIFY_START_OF_STREAM failed: " +
             livekit_ffi::mediafoundation::HresultText(hr);
    return false;
  }
  streaming_ = true;
  input_ready_ = false;
  first_sample_ = true;
  pending_frames_.clear();
  parameter_sets_.clear();
  return true;
}

bool MediaFoundationH264Encoder::FallBackToSoftware(const std::string& reason,
                                                    std::string* error) {
  livekit_ffi::EncoderDiagnostic(
      "Media Foundation: encode failed within the first frames (" + reason +
      "); switching to the software MFT");
  RTC_LOG(LS_WARNING) << "Media Foundation: encode failed within the first "
                         "frames ("
                      << reason << "); switching to the software MFT";
  ResetPipeline();
  std::string software_error;
  if (!TryInitialize(codec_, /*include_hardware=*/false, &software_error)) {
    *error = reason + "; software fallback failed: " + software_error;
    livekit_ffi::EncoderDiagnostic(
        "Media Foundation: software fallback failed: " + software_error);
    RTC_LOG(LS_ERROR) << "Media Foundation: the software MFT also failed: "
                      << software_error;
    return false;
  }
  // The new MFT starts from the media type's bitrate; the share had already
  // moved to the current allocation.
  if (configuration_.target_bps > 0) {
    VideoBitrateAllocation allocation;
    allocation.SetBitrate(0, 0, configuration_.target_bps);
    SetRates(RateControlParameters(allocation, configuration_.max_frame_rate));
  }
  return true;
}

int32_t MediaFoundationH264Encoder::RegisterEncodeCompleteCallback(
    EncodedImageCallback* callback) {
  encoded_image_callback_ = callback;
  return WEBRTC_VIDEO_CODEC_OK;
}

void MediaFoundationH264Encoder::ResetPipeline() {
  if (transform_ && streaming_) {
    // An encoder (Microsoft's software one included, unless low-latency mode
    // was taken) may hold a few pictures back. Drain them before the types go
    // away: the last inputs would otherwise be lost, and a test counting one
    // output per input would come up short.
    FlushOutputs();
    HRESULT hr =
        transform_->ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
    if (FAILED(hr)) {
      RTC_LOG(LS_WARNING) << "Media Foundation: "
                             "MFT_MESSAGE_NOTIFY_END_OF_STREAM: "
                          << livekit_ffi::mediafoundation::HresultText(hr);
    }
    hr = transform_->ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
    if (FAILED(hr)) {
      RTC_LOG(LS_WARNING) << "Media Foundation: "
                             "MFT_MESSAGE_NOTIFY_END_STREAMING: "
                          << livekit_ffi::mediafoundation::HresultText(hr);
    }
    // No FLUSH: the transform is released next, so there is no stream state
    // to clear, and Microsoft's software MFT answers E_FAIL to
    // MFT_MESSAGE_COMMAND_FLUSH.
    streaming_ = false;
  }

  events_.Reset();
  device_manager_.Reset();
  d3d_textures_.clear();
  d3d_context_.Reset();
  d3d_device_.Reset();
  memory_buffers_.clear();
  transform_.Reset();
  async_ = false;
  d3d_ = false;
  hardware_ = false;
  input_ready_ = false;
  first_sample_ = true;
  input_is_nv12_ = true;
  input_buffer_size_ = 0;
  mft_name_.clear();
  pending_frames_.clear();
  parameter_sets_.clear();
  nv12_.clear();
  next_input_ = 0;
  output_buffer_size_ = 0;
  encode_calls_ = 0;
}

int32_t MediaFoundationH264Encoder::Release() {
  ResetPipeline();
  if (com_should_uninitialize_ && GetCurrentThreadId() == com_thread_) {
    CoUninitialize();
  }
  com_should_uninitialize_ = false;
  com_initialized_ = false;
  com_thread_ = 0;
  return WEBRTC_VIDEO_CODEC_OK;
}

int32_t MediaFoundationH264Encoder::Encode(
    const VideoFrame& input_frame,
    const std::vector<VideoFrameType>* frame_types) {
  if (!transform_ || !streaming_) {
    return WEBRTC_VIDEO_CODEC_UNINITIALIZED;
  }
  if (!encoded_image_callback_) {
    RTC_LOG(LS_WARNING)
        << "InitEncode() has been called, but a callback function "
           "has not been set with RegisterEncodeCompleteCallback()";
    return WEBRTC_VIDEO_CODEC_UNINITIALIZED;
  }

  webrtc::scoped_refptr<I420BufferInterface> frame_buffer =
      input_frame.video_frame_buffer()->ToI420();
  if (!frame_buffer) {
    Failed("Encode: ToI420 produced no buffer from " +
           std::string(VideoFrameBufferTypeToString(
               input_frame.video_frame_buffer()->type())) +
           " (no HRESULT)");
    return WEBRTC_VIDEO_CODEC_ENCODER_FAILURE;
  }
  RTC_CHECK(frame_buffer->type() == VideoFrameBuffer::Type::kI420 ||
            frame_buffer->type() == VideoFrameBuffer::Type::kI420A);

  bool send_key_frame =
      (configuration_.key_frame_request && configuration_.sending) ||
      (frame_types && !frame_types->empty() &&
       (*frame_types)[0] == VideoFrameType::kVideoFrameKey);
  if (send_key_frame) {
    configuration_.key_frame_request = false;
  }

  // The frame may be a pixel larger than what the MFT was set up for (an odd
  // source size cropped to the largest even size); SubmitFrame converts only
  // configuration_.width x configuration_.height.
  RTC_DCHECK_GE(frame_buffer->width(), configuration_.width);
  RTC_DCHECK_GE(frame_buffer->height(), configuration_.height);

  if (!configuration_.sending) {
    return WEBRTC_VIDEO_CODEC_NO_OUTPUT;
  }
  if (frame_types != nullptr && !frame_types->empty() &&
      (*frame_types)[0] == VideoFrameType::kEmptyFrame) {
    return WEBRTC_VIDEO_CODEC_NO_OUTPUT;
  }

  // A hardware MFT that failed within the first frames of a share is replaced
  // by the software one before libwebrtc gives up on H.264 and switches the
  // sender to VP8 behind the SFU's back. One retry, and only for hardware.
  // No output after an input is normal: the MFT may hold the picture for a
  // later frame, or ask for more input first. Encode() then returns OK with no
  // EncodedImage; the next call (or the flush in Release) takes it.
  constexpr uint32_t kFallbackEncodeCalls = 30;
  ++encode_calls_;
  const bool can_fall_back =
      hardware_ && encode_calls_ <= kFallbackEncodeCalls;
  const auto attempt = [&](bool keyframe, std::string* error) {
    if (!SubmitFrame(input_frame, *frame_buffer, keyframe, error)) {
      return false;
    }
    return async_ ? PumpAsyncForOutput(error) : ProcessOutputs(error);
  };

  std::string error;
  if (!attempt(send_key_frame, &error)) {
    std::string fallback_error;
    if (!can_fall_back || !FallBackToSoftware(error, &fallback_error)) {
      Failed(fallback_error.empty() ? error : fallback_error);
      return WEBRTC_VIDEO_CODEC_ENCODER_FAILURE;
    }
    // The software MFT has no sequence yet: its first picture must be an IDR.
    error.clear();
    if (!attempt(/*keyframe=*/true, &error)) {
      Failed(error);
      return WEBRTC_VIDEO_CODEC_ENCODER_FAILURE;
    }
  }
  return WEBRTC_VIDEO_CODEC_OK;
}

bool MediaFoundationH264Encoder::SubmitFrame(
    const webrtc::VideoFrame& frame,
    const webrtc::I420BufferInterface& buffer,
    bool keyframe,
    std::string* error) {
  if (async_ && !input_ready_) {
    if (!WaitForNeedInput(error)) {
      return false;
    }
  }

  // A refused keyframe request is not fatal (the frame is encoded as a P
  // frame), but it is an error worth reporting: the caller asked for an IDR.
  SetForceKeyFrame(keyframe);
  Microsoft::WRL::ComPtr<IMFSample> sample;
  HRESULT hr = MFCreateSample(sample.ReleaseAndGetAddressOf());
  if (FAILED(hr) || !sample) {
    *error = "MFCreateSample failed: " +
             livekit_ffi::mediafoundation::HresultText(hr);
    return false;
  }

  // Media Foundation samples carry 100 ns units. The encoder's rate control
  // and the output timestamps use them; leaving them out is not an error, but
  // some MFTs pace their output from them.
  const LONGLONG sample_time = static_cast<LONGLONG>(frame.timestamp_us()) * 10;
  const double frames_per_second =
      configuration_.max_frame_rate > 0 ? configuration_.max_frame_rate : 30.0;
  const LONGLONG duration = std::max<LONGLONG>(
      1, static_cast<LONGLONG>(10000000.0 / frames_per_second + 0.5));
  hr = sample->SetSampleTime(sample_time);
  if (FAILED(hr)) {
    *error = "SetSampleTime failed: " +
             livekit_ffi::mediafoundation::HresultText(hr);
    return false;
  }
  hr = sample->SetSampleDuration(duration);
  if (FAILED(hr)) {
    *error = "SetSampleDuration failed: " +
             livekit_ffi::mediafoundation::HresultText(hr);
    return false;
  }
  if (first_sample_) {
    // Start a fresh sequence rather than continuing whatever came before.
    hr = sample->SetUINT32(MFSampleExtension_Discontinuity, TRUE);
    if (FAILED(hr)) {
      RTC_LOG(LS_WARNING)
          << "Media Foundation: MFSampleExtension_Discontinuity: "
          << livekit_ffi::mediafoundation::HresultText(hr);
    }
  }

  const uint32_t width = static_cast<uint32_t>(configuration_.width);
  const uint32_t height = static_cast<uint32_t>(configuration_.height);
  const uint32_t stride = width;
  const size_t size = static_cast<size_t>(stride) * height * 3 / 2;
  const size_t input_index = next_input_ % kInputBufferCount;
  ++next_input_;

  if (d3d_) {
    if (nv12_.size() != size) {
      nv12_.resize(size);
    }
    uint8_t* dst_y = nv12_.data();
    uint8_t* dst_uv = dst_y + static_cast<size_t>(stride) * height;
    libyuv::I420ToNV12(buffer.DataY(), buffer.StrideY(), buffer.DataU(),
                       buffer.StrideU(), buffer.DataV(), buffer.StrideV(),
                       dst_y, static_cast<int>(stride), dst_uv,
                       static_cast<int>(stride), static_cast<int>(width),
                       static_cast<int>(height));
    ID3D11Texture2D* texture = d3d_textures_[input_index].Get();
    d3d_context_->UpdateSubresource(texture, 0, nullptr, nv12_.data(), stride,
                                    0);
    Microsoft::WRL::ComPtr<IMFMediaBuffer> surface;
    hr = MFCreateDXGISurfaceBuffer(__uuidof(ID3D11Texture2D), texture, 0, FALSE,
                                   surface.ReleaseAndGetAddressOf());
    if (FAILED(hr) || !surface) {
      *error = "MFCreateDXGISurfaceBuffer failed: " +
               livekit_ffi::mediafoundation::HresultText(hr);
      return false;
    }
    hr = sample->AddBuffer(surface.Get());
  } else {
    IMFMediaBuffer* input = memory_buffers_[input_index].Get();
    BYTE* data = nullptr;
    DWORD capacity = 0;
    hr = input->Lock(&data, &capacity, nullptr);
    if (FAILED(hr) || !data) {
      *error = "locking the input buffer failed: " +
               livekit_ffi::mediafoundation::HresultText(hr);
      return false;
    }
    if (capacity < size) {
      input->Unlock();
      *error = "the input buffer holds " + std::to_string(capacity) +
               " bytes, " + std::to_string(size) + " are needed (no HRESULT)";
      return false;
    }
    if (input_is_nv12_) {
      uint8_t* dst_uv = data + static_cast<size_t>(stride) * height;
      libyuv::I420ToNV12(buffer.DataY(), buffer.StrideY(), buffer.DataU(),
                         buffer.StrideU(), buffer.DataV(), buffer.StrideV(),
                         data, static_cast<int>(stride), dst_uv,
                         static_cast<int>(stride), static_cast<int>(width),
                         static_cast<int>(height));
    } else {
      // I420/IYUV: Y, then U and V, the 4:2:0 planes packed. The Y stride is
      // MF_MT_DEFAULT_STRIDE; each chroma plane is half as wide.
      uint8_t* dst_u = data + static_cast<size_t>(stride) * height;
      uint8_t* dst_v = dst_u + static_cast<size_t>(stride / 2) * (height / 2);
      libyuv::I420Copy(buffer.DataY(), buffer.StrideY(), buffer.DataU(),
                       buffer.StrideU(), buffer.DataV(), buffer.StrideV(), data,
                       static_cast<int>(stride), dst_u,
                       static_cast<int>(stride / 2), dst_v,
                       static_cast<int>(stride / 2), static_cast<int>(width),
                       static_cast<int>(height));
    }
    input->Unlock();
    hr = input->SetCurrentLength(static_cast<DWORD>(size));
    if (FAILED(hr)) {
      *error = "SetCurrentLength failed: " +
               livekit_ffi::mediafoundation::HresultText(hr);
      return false;
    }
    hr = sample->AddBuffer(input);
  }
  if (FAILED(hr)) {
    *error =
        "AddBuffer failed: " + livekit_ffi::mediafoundation::HresultText(hr);
    return false;
  }

  hr = transform_->ProcessInput(0, sample.Get(), 0);
  if (hr == MF_E_NOTACCEPTING) {
    // The MFT has output waiting: the encoder contract says it refuses input
    // until the client takes it. True for synchronous MFTs too, not just
    // asynchronous ones.
    std::string drain_error;
    const bool drained =
        async_ ? WaitForNeedInput(&drain_error) : ProcessOutputs(&drain_error);
    if (!drained) {
      *error = "ProcessInput returned MF_E_NOTACCEPTING and draining failed: " +
               drain_error;
      return false;
    }
    hr = transform_->ProcessInput(0, sample.Get(), 0);
  }
  if (FAILED(hr)) {
    *error =
        "ProcessInput failed: " + livekit_ffi::mediafoundation::HresultText(hr);
    return false;
  }
  first_sample_ = false;
  // Only after the MFT took it: a wait above may have delivered an earlier
  // frame's output, and the timestamp queue is matched in order.
  pending_frames_.emplace_back(frame.rtp_timestamp(), keyframe);
  while (pending_frames_.size() > kMaxPendingFrames) {
    pending_frames_.pop_front();
  }
  input_ready_ = false;
  return true;
}

bool MediaFoundationH264Encoder::NextEvent(
    Microsoft::WRL::ComPtr<IMFMediaEvent>* event,
    uint32_t timeout_ms,
    std::string* error) {
  if (!events_) {
    *error = "GetEvent: the MFT has no event generator (no HRESULT)";
    return false;
  }
  const ULONGLONG deadline = GetTickCount64() + timeout_ms;
  while (true) {
    HRESULT hr = events_->GetEvent(MF_EVENT_FLAG_NO_WAIT,
                                   event->ReleaseAndGetAddressOf());
    if (SUCCEEDED(hr) && *event) {
      return true;
    }
    if (hr != MF_E_NO_EVENTS_AVAILABLE) {
      *error = "GetEvent: " + livekit_ffi::mediafoundation::HresultText(hr);
      return false;
    }
    if (GetTickCount64() >= deadline) {
      *error = "GetEvent timed out after " + std::to_string(timeout_ms) +
               " ms (no HRESULT)";
      return false;
    }
    Sleep(1);
  }
}

bool MediaFoundationH264Encoder::WaitForNeedInput(std::string* error) {
  while (true) {
    Microsoft::WRL::ComPtr<IMFMediaEvent> event;
    if (!NextEvent(&event, 5000, error)) {
      return false;
    }
    MediaEventType type = MEUnknown;
    HRESULT hr = event->GetType(&type);
    if (FAILED(hr)) {
      *error = "IMFMediaEvent::GetType: " +
               livekit_ffi::mediafoundation::HresultText(hr);
      return false;
    }
    if (type == METransformNeedInput) {
      input_ready_ = true;
      return true;
    }
    if (type == METransformHaveOutput) {
      if (ProcessOneOutput(error) < 0) {
        return false;
      }
      continue;
    }
    if (type == MEError) {
      HRESULT status = E_FAIL;
      event->GetStatus(&status);
      *error = "the MFT reported MEError: " +
               livekit_ffi::mediafoundation::HresultText(status);
      return false;
    }
  }
}

bool MediaFoundationH264Encoder::PumpAsyncForOutput(std::string* error) {
  if (!events_) {
    *error = "GetEvent: the MFT has no event generator (no HRESULT)";
    return false;
  }
  // Deliver what is ready now. An encoder may hold the picture back for a
  // later frame and ask for more input first, so no output is not an error:
  // Encode() returns OK with no EncodedImage and the next call (or the flush
  // in Release) takes it.
  const ULONGLONG deadline = GetTickCount64() + kOutputWaitMs;
  size_t handled = 0;
  while (handled < kMaxOutputsPerCall) {
    Microsoft::WRL::ComPtr<IMFMediaEvent> event;
    HRESULT hr = events_->GetEvent(MF_EVENT_FLAG_NO_WAIT,
                                   event.ReleaseAndGetAddressOf());
    if (hr == MF_E_NO_EVENTS_AVAILABLE) {
      if (handled > 0 || GetTickCount64() >= deadline) {
        return true;
      }
      Sleep(1);
      continue;
    }
    if (FAILED(hr) || !event) {
      *error = "GetEvent: " + livekit_ffi::mediafoundation::HresultText(hr);
      return false;
    }
    ++handled;
    MediaEventType type = MEUnknown;
    hr = event->GetType(&type);
    if (FAILED(hr)) {
      *error = "IMFMediaEvent::GetType: " +
               livekit_ffi::mediafoundation::HresultText(hr);
      return false;
    }
    if (type == METransformHaveOutput) {
      if (ProcessOneOutput(error) < 0) {
        return false;
      }
      continue;
    }
    if (type == METransformNeedInput) {
      input_ready_ = true;
      continue;
    }
    if (type == MEError) {
      HRESULT status = E_FAIL;
      event->GetStatus(&status);
      *error = "the MFT reported MEError: " +
               livekit_ffi::mediafoundation::HresultText(status);
      return false;
    }
  }
  return true;
}

bool MediaFoundationH264Encoder::ProcessOutputs(std::string* error) {
  for (size_t i = 0; i < kMaxOutputsPerCall; ++i) {
    const int result = ProcessOneOutput(error);
    if (result < 0) {
      return false;
    }
    if (result == 0) {
      return true;
    }
  }
  RTC_LOG(LS_WARNING) << "Media Foundation: " << MftDescription()
                      << " produced " << kMaxOutputsPerCall
                      << " outputs in one call; leaving the rest queued";
  return true;
}

int MediaFoundationH264Encoder::ProcessOneOutput(std::string* error) {
  std::vector<uint8_t> output;
  int stream_changes = 0;

  while (true) {
    MFT_OUTPUT_STREAM_INFO info = {};
    HRESULT hr = transform_->GetOutputStreamInfo(0, &info);
    if (FAILED(hr)) {
      *error = "GetOutputStreamInfo: " +
               livekit_ffi::mediafoundation::HresultText(hr);
      return -1;
    }
    if (info.cbSize > 0) {
      output_buffer_size_ = info.cbSize;
    }
    const DWORD storage_size = static_cast<DWORD>(
        output_buffer_size_ > 0 ? output_buffer_size_ : 4u * 1024u * 1024u);
    // MFCreateAlignedMemoryBuffer wants the alignment minus one; Media
    // Foundation recommends 16 even when the MFT asks for less.
    const DWORD output_alignment = std::max<DWORD>(info.cbAlignment, 16) - 1;

    MFT_OUTPUT_DATA_BUFFER buffer = {};
    buffer.dwStreamID = 0;
    Microsoft::WRL::ComPtr<IMFSample> sample;
    if ((info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES) == 0) {
      hr = MFCreateSample(sample.ReleaseAndGetAddressOf());
      if (FAILED(hr) || !sample) {
        *error = "MFCreateSample(out) failed: " +
                 livekit_ffi::mediafoundation::HresultText(hr);
        return -1;
      }
      Microsoft::WRL::ComPtr<IMFMediaBuffer> storage;
      hr = MFCreateAlignedMemoryBuffer(storage_size, output_alignment,
                                       storage.ReleaseAndGetAddressOf());
      if (FAILED(hr) || !storage) {
        *error = "MFCreateAlignedMemoryBuffer(" + std::to_string(storage_size) +
                 ") failed: " + livekit_ffi::mediafoundation::HresultText(hr);
        return -1;
      }
      hr = sample->AddBuffer(storage.Get());
      if (FAILED(hr)) {
        *error = "AddBuffer(out) failed: " +
                 livekit_ffi::mediafoundation::HresultText(hr);
        return -1;
      }
      buffer.pSample = sample.Get();
    }

    DWORD status = 0;
    hr = transform_->ProcessOutput(0, 1, &buffer, &status);
    if (buffer.pEvents) {
      buffer.pEvents->Release();
      buffer.pEvents = nullptr;
    }
    if (hr == MF_E_TRANSFORM_NEED_MORE_INPUT) {
      // Normal encoder latency, not an error: there is no output for this
      // input yet. Deliver anything earlier slices already formed.
      if (buffer.pSample && buffer.pSample != sample.Get()) {
        buffer.pSample->Release();
      }
      return output.empty() ? 0 : 1;
    }
    if (hr == MF_E_TRANSFORM_STREAM_CHANGE) {
      // The encoder updated its output type (Microsoft's software MFT adds
      // MF_MT_MPEG_SEQUENCE_HEADER this way). Take the new type and retry;
      // slices from before the change are not part of the new access unit.
      if (buffer.pSample && buffer.pSample != sample.Get()) {
        buffer.pSample->Release();
      }
      output.clear();
      if (++stream_changes > kMaxStreamChanges) {
        *error = "the MFT kept returning MF_E_TRANSFORM_STREAM_CHANGE (" +
                 livekit_ffi::mediafoundation::HresultText(
                     MF_E_TRANSFORM_STREAM_CHANGE) +
                 ") after " + std::to_string(kMaxStreamChanges) +
                 " renegotiations";
        return -1;
      }
      std::string renegotiate_error;
      if (!livekit_ffi::mediafoundation::RenegotiateOutputType(
              transform_.Get(), level_idc_, &renegotiate_error)) {
        *error = renegotiate_error;
        return -1;
      }
      RTC_LOG(LS_INFO) << "Media Foundation: " << MftDescription()
                       << " renegotiated its output type after "
                          "MF_E_TRANSFORM_STREAM_CHANGE";
      continue;
    }
    if (FAILED(hr) || !buffer.pSample) {
      if (buffer.pSample && buffer.pSample != sample.Get()) {
        buffer.pSample->Release();
      }
      *error =
          "ProcessOutput: " + livekit_ffi::mediafoundation::HresultText(hr);
      if (status != 0) {
        *error += " (MFT_OUTPUT_DATA_BUFFER status " +
                  livekit_ffi::mediafoundation::HresultText(
                      static_cast<HRESULT>(status)) +
                  ")";
      }
      return -1;
    }

    IMFSample* produced = buffer.pSample;
    Microsoft::WRL::ComPtr<IMFMediaBuffer> contiguous;
    hr = produced->ConvertToContiguousBuffer(
        contiguous.ReleaseAndGetAddressOf());
    if (FAILED(hr) || !contiguous) {
      if (produced != sample.Get()) {
        produced->Release();
      }
      *error = "ConvertToContiguousBuffer: " +
               livekit_ffi::mediafoundation::HresultText(hr);
      return -1;
    }
    BYTE* data = nullptr;
    DWORD capacity = 0;
    DWORD length = 0;
    hr = contiguous->Lock(&data, &capacity, &length);
    if (FAILED(hr)) {
      if (produced != sample.Get()) {
        produced->Release();
      }
      *error = "IMFMediaBuffer::Lock(out): " +
               livekit_ffi::mediafoundation::HresultText(hr);
      return -1;
    }
    output.insert(output.end(), data, data + length);
    contiguous->Unlock();
    if (produced != sample.Get()) {
      produced->Release();
    }
    if ((status & MFT_OUTPUT_DATA_BUFFER_INCOMPLETE) == 0) {
      break;
    }
  }

  if (output.empty()) {
    // ProcessOutput said S_OK but produced nothing: not an error, just no
    // frame yet.
    return 0;
  }

  uint32_t rtp_timestamp = 0;
  bool keyframe = false;
  if (!pending_frames_.empty()) {
    rtp_timestamp = pending_frames_.front().first;
    keyframe = pending_frames_.front().second;
    pending_frames_.pop_front();
  }
  DeliverOutput(output.data(), output.size(), rtp_timestamp, keyframe);
  return 1;
}

void MediaFoundationH264Encoder::DeliverOutput(const uint8_t* data,
                                               size_t size,
                                               uint32_t rtp_timestamp,
                                               bool keyframe) {
  if (size == 0) {
    return;
  }
  // Only a keyframe may need its parameter sets rewritten; a P frame goes
  // straight from the MFT's buffer into the EncodedImage.
  std::vector<uint8_t> modified;
  const uint8_t* bytes = data;
  size_t bytes_size = size;
  if (keyframe) {
    modified = WithParameterSets(data, size);
    PatchConstrainedBaselineSps(modified.data(), modified.size());
    RememberParameterSets(modified.data(), modified.size());
    bytes = modified.data();
    bytes_size = modified.size();
  }

  encoded_image_.SetEncodedData(EncodedImageBuffer::Create(bytes, bytes_size));
  h264_bitstream_parser_.ParseBitstream(encoded_image_);
  encoded_image_.qp_ = h264_bitstream_parser_.GetLastSliceQp().value_or(-1);
  encoded_image_._encodedWidth = configuration_.width;
  encoded_image_._encodedHeight = configuration_.height;
  encoded_image_.SetRtpTimestamp(rtp_timestamp);
  encoded_image_._frameType = keyframe ? VideoFrameType::kVideoFrameKey
                                       : VideoFrameType::kVideoFrameDelta;

  CodecSpecificInfo codec_specific;
  codec_specific.codecType = kVideoCodecH264;
  codec_specific.codecSpecific.H264.packetization_mode = packetization_mode_;
  codec_specific.codecSpecific.H264.temporal_idx = kNoTemporalIdx;
  codec_specific.codecSpecific.H264.base_layer_sync = false;
  codec_specific.codecSpecific.H264.idr_frame = keyframe;
  if (encoded_image_callback_) {
    encoded_image_callback_->OnEncodedImage(encoded_image_, &codec_specific);
  }
}

std::vector<uint8_t> MediaFoundationH264Encoder::WithParameterSets(
    const uint8_t* data,
    size_t size) {
  bool has_sps = false;
  for (const NalUnit& unit : NalUnits(data, size)) {
    if (unit.type == 7) {
      has_sps = true;
      break;
    }
  }
  if (has_sps || parameter_sets_.empty()) {
    return std::vector<uint8_t>(data, data + size);
  }
  std::vector<uint8_t> out;
  out.reserve(parameter_sets_.size() + size);
  out.insert(out.end(), parameter_sets_.begin(), parameter_sets_.end());
  out.insert(out.end(), data, data + size);
  return out;
}

void MediaFoundationH264Encoder::RememberParameterSets(const uint8_t* data,
                                                       size_t size) {
  std::vector<uint8_t> sets;
  bool has_sps = false;
  bool has_pps = false;
  for (const NalUnit& unit : NalUnits(data, size)) {
    if (unit.type != 7 && unit.type != 8) {
      continue;
    }
    has_sps = has_sps || unit.type == 7;
    has_pps = has_pps || unit.type == 8;
    sets.insert(sets.end(), data + unit.start_code, data + unit.end);
  }
  if (has_sps && has_pps) {
    parameter_sets_ = std::move(sets);
  }
}

std::string MediaFoundationH264Encoder::MftDescription() const {
  if (mft_name_.empty()) {
    return "H.264 encoder MFT";
  }
  return (hardware_ ? "hardware MFT \"" : "software MFT \"") + mft_name_ + "\"";
}

std::string MediaFoundationH264Encoder::Failed(const std::string& detail) {
  const std::string text = detail + " (" + MftDescription() + ")";
  RTC_LOG(LS_ERROR) << "Media Foundation: " << text;
  livekit_ffi::mediafoundation::SetLastError(text);
  return text;
}

std::string MediaFoundationH264Encoder::Failed(const std::string& step,
                                               HRESULT hr) {
  return Failed(step + ": " + livekit_ffi::mediafoundation::HresultText(hr));
}

bool MediaFoundationH264Encoder::SetForceKeyFrame(bool keyframe) {
  if (!keyframe || !transform_) {
    return true;
  }
  Microsoft::WRL::ComPtr<ICodecAPI> api;
  HRESULT hr = transform_->QueryInterface(IID_PPV_ARGS(api.GetAddressOf()));
  if (FAILED(hr) || !api) {
    Failed("ICodecAPI for CODECAPI_AVEncVideoForceKeyFrame", hr);
    return false;
  }
  VARIANT value = Uint32Variant(1);
  hr = api->SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &value);
  if (FAILED(hr)) {
    Failed("CODECAPI_AVEncVideoForceKeyFrame", hr);
    return false;
  }
  return true;
}

void MediaFoundationH264Encoder::FlushOutputs() {
  if (!transform_ || !streaming_) {
    return;
  }
  if (async_) {
    DrainOutputs();
    return;
  }
  // A synchronous MFT hands held pictures back only after COMMAND_DRAIN and a
  // ProcessOutput until MF_E_TRANSFORM_NEED_MORE_INPUT.
  const HRESULT hr = transform_->ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0);
  if (FAILED(hr)) {
    Failed("MFT_MESSAGE_COMMAND_DRAIN", hr);
  }
  std::string error;
  if (!ProcessOutputs(&error)) {
    Failed(error);
  }
}

void MediaFoundationH264Encoder::DrainOutputs() {
  HRESULT hr = transform_->ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0);
  if (FAILED(hr)) {
    Failed("MFT_MESSAGE_COMMAND_DRAIN", hr);
    return;
  }
  // Bounded: a broken driver must not hang a share's stop. One output per
  // input arrives while encoding, so there is usually nothing left.
  const ULONGLONG deadline = GetTickCount64() + 1000;
  while (GetTickCount64() < deadline) {
    Microsoft::WRL::ComPtr<IMFMediaEvent> event;
    hr = events_->GetEvent(MF_EVENT_FLAG_NO_WAIT,
                           event.ReleaseAndGetAddressOf());
    if (hr == MF_E_NO_EVENTS_AVAILABLE) {
      if (pending_frames_.empty()) {
        return;
      }
      Sleep(1);
      continue;
    }
    if (FAILED(hr) || !event) {
      Failed("GetEvent while draining", hr);
      return;
    }
    MediaEventType type = MEUnknown;
    hr = event->GetType(&type);
    if (FAILED(hr)) {
      Failed("IMFMediaEvent::GetType while draining", hr);
      return;
    }
    if (type == METransformHaveOutput) {
      std::string error;
      if (ProcessOneOutput(&error) < 0) {
        Failed(error);
        return;
      }
    } else if (type == METransformDrainComplete) {
      return;
    } else if (type == MEError) {
      HRESULT status = E_FAIL;
      event->GetStatus(&status);
      Failed("MEError while draining", status);
      return;
    }
  }
  RTC_LOG(LS_WARNING) << "Media Foundation: draining " << MftDescription()
                      << " timed out (no HRESULT)";
}

void MediaFoundationH264Encoder::SetRates(
    const RateControlParameters& parameters) {
  if (!transform_) {
    RTC_LOG(LS_WARNING) << "Media Foundation: SetRates() while uninitialized.";
    return;
  }
  if (parameters.framerate_fps < 1.0) {
    RTC_LOG(LS_WARNING) << "Invalid frame rate: " << parameters.framerate_fps;
    return;
  }
  if (parameters.bitrate.get_sum_bps() == 0) {
    configuration_.SetStreamState(false);
    return;
  }

  codec_.maxFramerate = static_cast<uint32_t>(parameters.framerate_fps);
  configuration_.target_bps = parameters.bitrate.GetSpatialLayerSum(0);
  configuration_.max_frame_rate = parameters.framerate_fps;

  if (configuration_.target_bps == 0) {
    configuration_.SetStreamState(false);
    return;
  }
  configuration_.SetStreamState(true);

  Microsoft::WRL::ComPtr<ICodecAPI> api;
  HRESULT hr = transform_->QueryInterface(IID_PPV_ARGS(api.GetAddressOf()));
  if (FAILED(hr) || !api) {
    RTC_LOG(LS_WARNING) << "Media Foundation: SetRates: ICodecAPI unavailable ("
                        << livekit_ffi::mediafoundation::HresultText(hr)
                        << "); the bitrate stays at the media type's value";
    return;
  }
  VARIANT bitrate = Uint32Variant(configuration_.target_bps);
  hr = api->SetValue(&CODECAPI_AVEncCommonMeanBitRate, &bitrate);
  if (FAILED(hr)) {
    RTC_LOG(LS_WARNING)
        << "Media Foundation: SetRates: CODECAPI_AVEncCommonMeanBitRate: "
        << livekit_ffi::mediafoundation::HresultText(hr);
  }
  VARIANT framerate =
      RatioVariant(static_cast<uint32_t>(parameters.framerate_fps), 1);
  hr = api->SetValue(&CODECAPI_AVEncVideoOutputFrameRate, &framerate);
  if (FAILED(hr)) {
    RTC_LOG(LS_WARNING)
        << "Media Foundation: SetRates: CODECAPI_AVEncVideoOutputFrameRate: "
        << livekit_ffi::mediafoundation::HresultText(hr);
  }
}

VideoEncoder::EncoderInfo MediaFoundationH264Encoder::GetEncoderInfo() const {
  EncoderInfo info;
  info.supports_native_handle = false;
  const std::string name = mft_name_.empty()
                               ? livekit_ffi::mediafoundation::EncoderName()
                               : mft_name_;
  info.implementation_name = name.empty() ? "Media Foundation H.264 encoder"
                                          : "Media Foundation (" + name + ")";
  info.scaling_settings = VideoEncoder::ScalingSettings::kOff;
  // Media Foundation takes NV12/I420: a 4:2:0 frame cannot have an odd last row
  // or column. Without this libwebrtc passed the quarter layer of an ultrawide
  // 1920x804 capture to the MFT as 480x201, InitEncode failed, and the share
  // fell back to VP8 behind the SFU's back.
  info.requested_resolution_alignment = 2;
  info.apply_alignment_to_all_simulcast_layers = true;
  info.is_hardware_accelerated = hardware_;
  info.supports_simulcast = false;
  info.preferred_pixel_formats = {VideoFrameBuffer::Type::kI420};
  return info;
}

void MediaFoundationH264Encoder::LayerConfig::SetStreamState(bool send_stream) {
  if (send_stream && !sending) {
    // Need a key frame if we have not sent this stream before.
    key_frame_request = true;
  }
  sending = send_stream;
}

}  // namespace webrtc
