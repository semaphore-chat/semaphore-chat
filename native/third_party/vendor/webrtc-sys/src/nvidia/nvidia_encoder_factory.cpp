#include "nvidia_encoder_factory.h"

#include <algorithm>
#include <cstring>
#include <map>
#include <memory>
#include <string>
#include <utility>
#include <vector>

#include "absl/container/inlined_vector.h"
#include "api/video_codecs/scalability_mode.h"
#include "av1_encoder_impl.h"
#include "cuda_context.h"
#include "h264_encoder_impl.h"
#include "h265_encoder_impl.h"
#include "nvenc_probe.h"
#include "rtc_base/logging.h"

namespace webrtc {

namespace {

// Semaphore patch: the NVENC encoder holds the CUDA context's reference. The factory does not:
// it lives for the peer connection factory's life (a call, at least), while the context has to
// go when the encoders do. Each layer of a simulcast has its own encoder, and so its own
// reference; CudaContext destroys the context when the last encoder is destroyed. The reference
// is not dropped in Release(): WebRTC may initialise the same encoder again afterwards, and the
// NVIDIA encoder keeps the context handle it was built with.
class CudaReferencedEncoder : public VideoEncoder {
 public:
  CudaReferencedEncoder(livekit_ffi::CudaContext* context,
                        std::unique_ptr<VideoEncoder> encoder)
      : context_(context), encoder_(std::move(encoder)) {}

  ~CudaReferencedEncoder() override {
    encoder_.reset();
    context_->Shutdown();
  }

  int32_t InitEncode(const VideoCodec* codec_settings,
                     const Settings& settings) override {
    return encoder_->InitEncode(codec_settings, settings);
  }

  int32_t RegisterEncodeCompleteCallback(
      EncodedImageCallback* callback) override {
    return encoder_->RegisterEncodeCompleteCallback(callback);
  }

  int32_t Release() override {
    return encoder_->Release();
  }

  int32_t Encode(const VideoFrame& frame,
                 const std::vector<VideoFrameType>* frame_types) override {
    return encoder_->Encode(frame, frame_types);
  }

  void SetRates(const RateControlParameters& parameters) override {
    encoder_->SetRates(parameters);
  }

  void SetFecControllerOverride(
      FecControllerOverride* fec_controller_override) override {
    encoder_->SetFecControllerOverride(fec_controller_override);
  }

  void OnPacketLossRateUpdate(float packet_loss_rate) override {
    encoder_->OnPacketLossRateUpdate(packet_loss_rate);
  }

  void OnRttUpdate(int64_t rtt_ms) override {
    encoder_->OnRttUpdate(rtt_ms);
  }

  void OnLossNotification(
      const LossNotification& loss_notification) override {
    encoder_->OnLossNotification(loss_notification);
  }

  EncoderInfo GetEncoderInfo() const override {
    return encoder_->GetEncoderInfo();
  }

 private:
  livekit_ffi::CudaContext* context_;
  std::unique_ptr<VideoEncoder> encoder_;
};

}  // namespace

NvidiaVideoEncoderFactory::NvidiaVideoEncoderFactory() {
  std::map<std::string, std::string> baselineParameters = {
      {"profile-level-id", "42e01f"},
      {"level-asymmetry-allowed", "1"},
      {"packetization-mode", "1"},
  };
  supported_formats_.push_back(SdpVideoFormat("H264", baselineParameters));

  // Advertise HEVC/H265 with default parameters.
  supported_formats_.push_back(SdpVideoFormat("H265"));
  // Some stacks use 'HEVC' name.
  supported_formats_.push_back(SdpVideoFormat("HEVC"));

  // Semaphore patch: never probes here. AV1 is listed only once a share's probe has confirmed
  // it, because finding out needs CUDA (and a peer connection made before the probe was never
  // offered AV1 anyway). The app publishes H.264.
  if (IsAv1Supported()) {
    absl::InlinedVector<ScalabilityMode, kScalabilityModeCount>
        scalability_modes;
    scalability_modes.push_back(ScalabilityMode::kL1T1);
    supported_formats_.push_back(
        SdpVideoFormat(SdpVideoFormat::AV1Profile0(), scalability_modes));
    RTC_LOG(LS_INFO) << "NVIDIA AV1 NVENC encoder is available.";
  }
}

NvidiaVideoEncoderFactory::~NvidiaVideoEncoderFactory() = default;

namespace {

// Semaphore patch: what files say until the probe has run, then what it found. A peer
// connection only ever offers the formats its factory listed when it was made, so listing
// nothing before the probe would mean listing nothing for a call that shares later.
livekit_ffi::NvencProbeResult CurrentProbeState() {
  return livekit_ffi::NvencProbeState();
}

}  // namespace

bool NvidiaVideoEncoderFactory::IsSupported() {
  switch (CurrentProbeState().state) {
    case livekit_ffi::NvencState::kNotProbed:
      return livekit_ffi::NvencLikely();
    case livekit_ffi::NvencState::kAvailable:
      return true;
    case livekit_ffi::NvencState::kUnavailable:
      return false;
  }
  return false;
}

bool NvidiaVideoEncoderFactory::IsAv1Supported() {
  const livekit_ffi::NvencProbeResult probe = livekit_ffi::NvencProbeState();
  return probe.state == livekit_ffi::NvencState::kAvailable &&
         probe.av1_supported;
}

std::unique_ptr<VideoEncoder> NvidiaVideoEncoderFactory::Create(
    const Environment& env,
    const SdpVideoFormat& format) {
  // An encoder is only made to encode, so probing here is still lazy; the app normally probes
  // already, off this thread. Nothing (and a fallback to another encoder) when the probe found
  // no encoder.
  if (livekit_ffi::ProbeNvenc().state != livekit_ffi::NvencState::kAvailable) {
    return nullptr;
  }
  // Check if the requested format is supported.
  for (const auto& supported_format : supported_formats_) {
    if (format.IsSameCodec(supported_format)) {
      auto* context = livekit_ffi::CudaContext::GetInstance();
      if (!context->Initialize()) {
        RTC_LOG(LS_ERROR) << "Failed to initialize CUDA context.";
        return nullptr;
      }
      if (format.name == "H264") {
        RTC_LOG(LS_INFO) << "Using NVIDIA HW encoder (NVENC) for H264";
        return std::make_unique<CudaReferencedEncoder>(
            context,
            std::make_unique<NvidiaH264EncoderImpl>(
                env, context->GetContext(), CU_MEMORYTYPE_DEVICE,
                NV_ENC_BUFFER_FORMAT_IYUV, format));
      }

      if (format.name == "H265" || format.name == "HEVC") {
        RTC_LOG(LS_INFO) << "Using NVIDIA HW encoder (NVENC) for H265/HEVC";
        return std::make_unique<CudaReferencedEncoder>(
            context,
            std::make_unique<NvidiaH265EncoderImpl>(
                env, context->GetContext(), CU_MEMORYTYPE_DEVICE,
                NV_ENC_BUFFER_FORMAT_IYUV, format));
      }

      if (format.name == "AV1") {
        RTC_LOG(LS_INFO) << "Using NVIDIA HW encoder (NVENC) for AV1";
        return std::make_unique<CudaReferencedEncoder>(
            context,
            std::make_unique<NvidiaAV1EncoderImpl>(
                env, context->GetContext(), CU_MEMORYTYPE_DEVICE,
                NV_ENC_BUFFER_FORMAT_IYUV, format));
      }
      context->Shutdown();
      return nullptr;
    }
  }
  return nullptr;
}

std::vector<SdpVideoFormat> NvidiaVideoEncoderFactory::GetSupportedFormats()
    const {
  if (!IsSupported()) {
    return {};
  }
  return supported_formats_;
}

std::vector<SdpVideoFormat> NvidiaVideoEncoderFactory::GetImplementations()
    const {
  return GetSupportedFormats();
}

}  // namespace webrtc
