// Semaphore patch: see mediafoundation_h264_encoder.h.

#include "mediafoundation_h264_encoder.h"

#include <algorithm>
#include <string>
#include <utility>
#include <vector>

#include "api/video/video_codec_constants.h"
#include "api/video_codecs/scalability_mode.h"
#include "common_video/libyuv/include/webrtc_libyuv.h"
#include "mediafoundation_common.h"
#include "modules/video_coding/include/video_error_codes.h"
#include "modules/video_coding/utility/simulcast_rate_allocator.h"
#include "rtc_base/checks.h"
#include "rtc_base/logging.h"
#include "rtc_base/time_utils.h"
#include "third_party/libyuv/include/libyuv/convert.h"

namespace webrtc {

namespace {

constexpr size_t kMaxPendingFrames = 8;
constexpr size_t kInputBufferCount = 3;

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
          H264EncoderSettings::Parse(format).packetization_mode) {}

MediaFoundationH264Encoder::~MediaFoundationH264Encoder() {
  Release();
}

int32_t MediaFoundationH264Encoder::InitEncode(
    const VideoCodec* inst,
    const VideoEncoder::Settings& settings) {
  (void)settings;
  if (!inst || inst->codecType != kVideoCodecH264) {
    return WEBRTC_VIDEO_CODEC_ERR_PARAMETER;
  }
  if (inst->maxFramerate == 0) {
    return WEBRTC_VIDEO_CODEC_ERR_PARAMETER;
  }
  if (inst->width < 1 || inst->height < 1) {
    return WEBRTC_VIDEO_CODEC_ERR_PARAMETER;
  }
  if (inst->width % 2 != 0 || inst->height % 2 != 0) {
    // NV12 needs even sizes; every simulcast layer has them.
    RTC_LOG(LS_ERROR) << "Media Foundation: odd frame size " << inst->width
                      << "x" << inst->height;
    return WEBRTC_VIDEO_CODEC_ERR_PARAMETER;
  }

  if (Release() != WEBRTC_VIDEO_CODEC_OK) {
    return WEBRTC_VIDEO_CODEC_ERROR;
  }

  codec_ = *inst;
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
    RTC_LOG(LS_ERROR) << "Media Foundation: CoInitializeEx failed";
    return WEBRTC_VIDEO_CODEC_ERROR;
  }

  if (!livekit_ffi::mediafoundation::EnsureStarted()) {
    RTC_LOG(LS_ERROR) << "Media Foundation: MFStartup failed";
    return WEBRTC_VIDEO_CODEC_ERROR;
  }

  std::string error;
  if (!InitializeTransform(codec_, &error)) {
    RTC_LOG(LS_ERROR) << "Media Foundation: " << error;
    Release();
    return WEBRTC_VIDEO_CODEC_ERROR;
  }

  SimulcastRateAllocator init_allocator(env_, codec_);
  VideoBitrateAllocation allocation =
      init_allocator.Allocate(VideoBitrateAllocationParameters(
          DataRate::KilobitsPerSec(codec_.startBitrate), codec_.maxFramerate));
  SetRates(RateControlParameters(allocation, codec_.maxFramerate));

  RTC_LOG(LS_INFO) << "Media Foundation H.264 encoder: " << mft_name_
                   << (hardware_ ? " (hardware)" : " (software)");
  return WEBRTC_VIDEO_CODEC_OK;
}

bool MediaFoundationH264Encoder::InitializeTransform(const VideoCodec& codec,
                                                     std::string* error) {
  std::string name;
  if (!livekit_ffi::mediafoundation::ActivateEncoder(true, &transform_, &name,
                                                     error)) {
    const std::string hardware_error = *error;
    if (!livekit_ffi::mediafoundation::ActivateEncoder(false, &transform_,
                                                       &name, error)) {
      *error = hardware_error + "; " + *error;
      return false;
    }
    hardware_ = false;
  } else {
    hardware_ = true;
  }
  mft_name_ = name;

  if (!livekit_ffi::mediafoundation::IsAsyncAndUnlock(transform_.Get(),
                                                      &async_)) {
    *error = "MF_TRANSFORM_ASYNC_UNLOCK failed";
    return false;
  }
  if (async_) {
    transform_.As(&events_);
    if (!events_) {
      *error = "the MFT has no IMFMediaEventGenerator";
      return false;
    }
  }

  if (hardware_) {
    if (!livekit_ffi::mediafoundation::CreateD3dDevice(
            &d3d_device_, &d3d_context_, &device_manager_, error)) {
      return false;
    }
    transform_->ProcessMessage(
        MFT_MESSAGE_SET_D3D_MANAGER,
        reinterpret_cast<ULONG_PTR>(device_manager_.Get()));
    d3d_ = true;
  }

  if (!livekit_ffi::mediafoundation::ConfigureEncoder(
          transform_.Get(), codec.width, codec.height, codec.maxFramerate,
          codec.startBitrate * 1000, d3d_, error)) {
    return false;
  }

  MFT_OUTPUT_STREAM_INFO output_info = {};
  HRESULT hr = transform_->GetOutputStreamInfo(0, &output_info);
  if (FAILED(hr)) {
    *error = "GetOutputStreamInfo failed";
    return false;
  }
  output_buffer_size_ =
      output_info.cbSize ? output_info.cbSize : 4u * 1024u * 1024u;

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
        *error = "CreateTexture2D(NV12) failed";
        return false;
      }
      d3d_textures_.push_back(std::move(texture));
    }
    nv12_.resize(static_cast<size_t>(codec.width) * codec.height * 3 / 2);
  } else {
    const size_t size = static_cast<size_t>(codec.width) * codec.height * 3 / 2;
    for (size_t i = 0; i < kInputBufferCount; ++i) {
      Microsoft::WRL::ComPtr<IMFMediaBuffer> buffer;
      hr = MFCreateMemoryBuffer(static_cast<DWORD>(size),
                                buffer.ReleaseAndGetAddressOf());
      if (FAILED(hr) || !buffer) {
        *error = "MFCreateMemoryBuffer failed";
        return false;
      }
      memory_buffers_.push_back(std::move(buffer));
    }
  }

  transform_->ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
  transform_->ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
  streaming_ = true;
  input_ready_ = false;
  pending_frames_.clear();
  parameter_sets_.clear();
  return true;
}

int32_t MediaFoundationH264Encoder::RegisterEncodeCompleteCallback(
    EncodedImageCallback* callback) {
  encoded_image_callback_ = callback;
  return WEBRTC_VIDEO_CODEC_OK;
}

int32_t MediaFoundationH264Encoder::Release() {
  if (transform_ && streaming_) {
    if (async_) {
      DrainOutputs();
    } else {
      // A synchronous MFT hands everything back in ProcessOutput; take the
      // last frame before tearing the types down.
      ProcessOutputs();
    }
    transform_->ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
    transform_->ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
    transform_->ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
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
  pending_frames_.clear();
  parameter_sets_.clear();
  nv12_.clear();
  next_input_ = 0;
  output_buffer_size_ = 0;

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
    RTC_LOG(LS_ERROR) << "Failed to convert "
                      << VideoFrameBufferTypeToString(
                             input_frame.video_frame_buffer()->type())
                      << " image to I420. Can't encode frame.";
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

  RTC_DCHECK_EQ(configuration_.width, frame_buffer->width());
  RTC_DCHECK_EQ(configuration_.height, frame_buffer->height());

  if (!configuration_.sending) {
    return WEBRTC_VIDEO_CODEC_NO_OUTPUT;
  }
  if (frame_types != nullptr && !frame_types->empty() &&
      (*frame_types)[0] == VideoFrameType::kEmptyFrame) {
    return WEBRTC_VIDEO_CODEC_NO_OUTPUT;
  }

  std::string error;
  if (!SubmitFrame(input_frame, *frame_buffer, send_key_frame, &error)) {
    RTC_LOG(LS_ERROR) << "Media Foundation: " << error;
    return WEBRTC_VIDEO_CODEC_ENCODER_FAILURE;
  }

  if (async_) {
    if (!PumpAsyncForOutput()) {
      RTC_LOG(LS_ERROR) << "Media Foundation: no output from the MFT";
      return WEBRTC_VIDEO_CODEC_ENCODER_FAILURE;
    }
  } else if (!ProcessOutputs()) {
    RTC_LOG(LS_ERROR) << "Media Foundation: ProcessOutput failed";
    return WEBRTC_VIDEO_CODEC_ENCODER_FAILURE;
  }
  return WEBRTC_VIDEO_CODEC_OK;
}

bool MediaFoundationH264Encoder::SubmitFrame(
    const webrtc::VideoFrame& frame,
    const webrtc::I420BufferInterface& buffer,
    bool keyframe,
    std::string* error) {
  if (async_ && !input_ready_) {
    if (!WaitForNeedInput()) {
      *error = "waiting for METransformNeedInput failed";
      return false;
    }
  }

  SetForceKeyFrame(keyframe);
  Microsoft::WRL::ComPtr<IMFSample> sample;
  HRESULT hr = MFCreateSample(sample.ReleaseAndGetAddressOf());
  if (FAILED(hr) || !sample) {
    *error = "MFCreateSample failed";
    return false;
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
      *error = "MFCreateDXGISurfaceBuffer failed";
      return false;
    }
    hr = sample->AddBuffer(surface.Get());
  } else {
    IMFMediaBuffer* input = memory_buffers_[input_index].Get();
    BYTE* data = nullptr;
    DWORD capacity = 0;
    hr = input->Lock(&data, &capacity, nullptr);
    if (FAILED(hr) || !data) {
      *error = "locking the input buffer failed";
      return false;
    }
    uint8_t* dst_uv = data + static_cast<size_t>(stride) * height;
    libyuv::I420ToNV12(buffer.DataY(), buffer.StrideY(), buffer.DataU(),
                       buffer.StrideU(), buffer.DataV(), buffer.StrideV(), data,
                       static_cast<int>(stride), dst_uv,
                       static_cast<int>(stride), static_cast<int>(width),
                       static_cast<int>(height));
    input->Unlock();
    input->SetCurrentLength(static_cast<DWORD>(size));
    hr = sample->AddBuffer(input);
  }
  if (FAILED(hr)) {
    *error = "AddBuffer failed";
    return false;
  }

  hr = transform_->ProcessInput(0, sample.Get(), 0);
  if (hr == MF_E_NOTACCEPTING && async_) {
    if (!WaitForNeedInput()) {
      *error = "the MFT never asked for the next frame";
      return false;
    }
    hr = transform_->ProcessInput(0, sample.Get(), 0);
  }
  if (FAILED(hr)) {
    *error = "ProcessInput failed";
    return false;
  }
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
    uint32_t timeout_ms) {
  const ULONGLONG deadline = GetTickCount64() + timeout_ms;
  while (true) {
    HRESULT hr = events_->GetEvent(MF_EVENT_FLAG_NO_WAIT,
                                   event->ReleaseAndGetAddressOf());
    if (SUCCEEDED(hr) && *event) {
      return true;
    }
    if (hr != MF_E_NO_EVENTS_AVAILABLE) {
      return false;
    }
    if (GetTickCount64() >= deadline) {
      return false;
    }
    Sleep(1);
  }
}

bool MediaFoundationH264Encoder::WaitForNeedInput() {
  while (true) {
    Microsoft::WRL::ComPtr<IMFMediaEvent> event;
    if (!NextEvent(&event, 5000)) {
      return false;
    }
    MediaEventType type = MEUnknown;
    event->GetType(&type);
    if (type == METransformNeedInput) {
      input_ready_ = true;
      return true;
    }
    if (type == METransformHaveOutput) {
      const int result = ProcessOneOutput();
      if (result < 0) {
        return false;
      }
      continue;
    }
    if (type == MEError) {
      return false;
    }
  }
}

bool MediaFoundationH264Encoder::PumpAsyncForOutput() {
  while (true) {
    Microsoft::WRL::ComPtr<IMFMediaEvent> event;
    if (!NextEvent(&event, 5000)) {
      return false;
    }
    MediaEventType type = MEUnknown;
    event->GetType(&type);
    if (type == METransformHaveOutput) {
      return ProcessOneOutput() >= 0;
    }
    if (type == METransformNeedInput) {
      input_ready_ = true;
      continue;
    }
    if (type == MEError) {
      return false;
    }
  }
}

bool MediaFoundationH264Encoder::ProcessOutputs() {
  while (true) {
    const int result = ProcessOneOutput();
    if (result < 0) {
      return false;
    }
    if (result == 0) {
      return true;
    }
  }
}

int MediaFoundationH264Encoder::ProcessOneOutput() {
  std::vector<uint8_t> output;
  MFT_OUTPUT_STREAM_INFO info = {};
  HRESULT hr = transform_->GetOutputStreamInfo(0, &info);
  if (FAILED(hr)) {
    return -1;
  }
  const DWORD storage_size = static_cast<DWORD>(
      output_buffer_size_ > 0 ? output_buffer_size_ : 4u * 1024u * 1024u);

  // A single output may be split over several MFT_OUTPUT_DATA_BUFFERs (the
  // INCOMPLETE status); the slices form one access unit.
  bool need_more_input = false;
  DWORD status = 0;
  do {
    MFT_OUTPUT_DATA_BUFFER buffer = {};
    buffer.dwStreamID = 0;
    Microsoft::WRL::ComPtr<IMFSample> sample;
    if ((info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES) == 0) {
      Microsoft::WRL::ComPtr<IMFMediaBuffer> storage;
      hr = MFCreateSample(sample.ReleaseAndGetAddressOf());
      if (FAILED(hr) || !sample) {
        return -1;
      }
      hr = MFCreateMemoryBuffer(storage_size, storage.ReleaseAndGetAddressOf());
      if (FAILED(hr) || !storage) {
        return -1;
      }
      sample->AddBuffer(storage.Get());
      buffer.pSample = sample.Get();
    }

    status = 0;
    hr = transform_->ProcessOutput(0, 1, &buffer, &status);
    if (buffer.pEvents) {
      buffer.pEvents->Release();
      buffer.pEvents = nullptr;
    }
    if (hr == MF_E_TRANSFORM_NEED_MORE_INPUT) {
      if (buffer.pSample && buffer.pSample != sample.Get()) {
        buffer.pSample->Release();
      }
      need_more_input = true;
      break;
    }
    if (hr == MF_E_TRANSFORM_STREAM_CHANGE) {
      if (buffer.pSample && buffer.pSample != sample.Get()) {
        buffer.pSample->Release();
      }
      RTC_LOG(LS_ERROR) << "Media Foundation: the MFT changed its output type";
      return -1;
    }
    if (FAILED(hr) || !buffer.pSample) {
      if (buffer.pSample && buffer.pSample != sample.Get()) {
        buffer.pSample->Release();
      }
      RTC_LOG(LS_ERROR) << "Media Foundation: ProcessOutput failed";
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
      return -1;
    }
    output.insert(output.end(), data, data + length);
    contiguous->Unlock();
    if (produced != sample.Get()) {
      produced->Release();
    }
  } while ((status & MFT_OUTPUT_DATA_BUFFER_INCOMPLETE) != 0);

  if (output.empty()) {
    return need_more_input ? 0 : 1;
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

void MediaFoundationH264Encoder::SetForceKeyFrame(bool keyframe) {
  if (!keyframe || !transform_) {
    return;
  }
  Microsoft::WRL::ComPtr<ICodecAPI> api;
  if (FAILED(transform_->QueryInterface(IID_PPV_ARGS(api.GetAddressOf()))) ||
      !api) {
    return;
  }
  VARIANT value = Uint32Variant(1);
  api->SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &value);
}

void MediaFoundationH264Encoder::DrainOutputs() {
  transform_->ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0);
  // Bounded: a broken driver must not hang a share's stop. One output per
  // input arrives while encoding, so there is usually nothing left.
  const ULONGLONG deadline = GetTickCount64() + 1000;
  while (GetTickCount64() < deadline) {
    Microsoft::WRL::ComPtr<IMFMediaEvent> event;
    HRESULT hr = events_->GetEvent(MF_EVENT_FLAG_NO_WAIT,
                                   event.ReleaseAndGetAddressOf());
    if (hr == MF_E_NO_EVENTS_AVAILABLE) {
      if (pending_frames_.empty()) {
        return;
      }
      Sleep(1);
      continue;
    }
    if (FAILED(hr) || !event) {
      return;
    }
    MediaEventType type = MEUnknown;
    event->GetType(&type);
    if (type == METransformHaveOutput) {
      if (ProcessOneOutput() < 0) {
        return;
      }
    } else if (type == METransformDrainComplete) {
      return;
    } else if (type == MEError) {
      return;
    }
  }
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
  if (FAILED(transform_->QueryInterface(IID_PPV_ARGS(api.GetAddressOf()))) ||
      !api) {
    return;
  }
  VARIANT bitrate = Uint32Variant(configuration_.target_bps);
  api->SetValue(&CODECAPI_AVEncCommonMeanBitRate, &bitrate);
  VARIANT framerate =
      RatioVariant(static_cast<uint32_t>(parameters.framerate_fps), 1);
  api->SetValue(&CODECAPI_AVEncVideoOutputFrameRate, &framerate);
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
