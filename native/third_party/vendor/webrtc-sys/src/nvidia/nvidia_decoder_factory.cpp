#include "nvidia_decoder_factory.h"

#include <modules/video_coding/codecs/h264/include/h264.h>

#include <cstdlib>
#include <memory>
#include <mutex>

#include "cuda_context.h"
#include "nvenc_probe.h"
#include "h264_decoder_impl.h"
#include "h265_decoder_impl.h"
#include "rtc_base/logging.h"

namespace webrtc {

namespace {

// Semaphore patch: the NVDEC decoder holds the CUDA context's reference. The factory does not:
// it lives for the peer connection factory's life (a call, at least), while the context has to
// go when the decoders do. Each decoder takes its own reference, and CudaContext destroys the
// context when the last encoder or decoder is destroyed. Release() does not drop it: WebRTC may
// configure and decode the same decoder again.
class CudaReferencedDecoder : public VideoDecoder {
 public:
  CudaReferencedDecoder(livekit_ffi::CudaContext* context,
                        std::unique_ptr<VideoDecoder> decoder)
      : context_(context), decoder_(std::move(decoder)) {}

  ~CudaReferencedDecoder() override {
    decoder_.reset();
    context_->Shutdown();
  }

  bool Configure(const Settings& settings) override {
    return decoder_->Configure(settings);
  }

  int32_t Decode(const EncodedImage& input_image,
                 int64_t render_time_ms) override {
    return decoder_->Decode(input_image, /*missing_frames=*/false,
                            render_time_ms);
  }

  int32_t Decode(const EncodedImage& input_image,
                 bool missing_frames,
                 int64_t render_time_ms) override {
    return decoder_->Decode(input_image, missing_frames, render_time_ms);
  }

  int32_t RegisterDecodeCompleteCallback(
      DecodedImageCallback* callback) override {
    return decoder_->RegisterDecodeCompleteCallback(callback);
  }

  int32_t Release() override { return decoder_->Release(); }

  DecoderInfo GetDecoderInfo() const override {
    return decoder_->GetDecoderInfo();
  }

 private:
  livekit_ffi::CudaContext* context_;
  std::unique_ptr<VideoDecoder> decoder_;
};

constexpr char kDisableNvdecEnvVar[] = "LK_DISABLE_NVDEC";

bool IsNvdecDisabledByEnv() {
  return std::getenv(kDisableNvdecEnvVar) != nullptr;
}

void LogNvdecDisabledByEnv() {
  static std::once_flag log_once;
  std::call_once(log_once, [] {
    RTC_LOG(LS_INFO) << "NVIDIA NVDEC disabled because " << kDisableNvdecEnvVar
                     << " is set.";
  });
}

}  // namespace

constexpr char kSdpKeyNameCodecImpl[] = "implementation_name";
constexpr char kCodecName[] = "NvCodec";

// Semaphore patch: no CUDA here. Finding the GPU's compute capability needs a CUDA context,
// and building this factory happens when a call starts; #1106 is what that cost. NVDEC's
// formats are listed from files alone (IsSupported), which is every GPU since Maxwell. A
// Kepler GPU is advertised formats it then fails to decode, and WebRTC falls back.
std::vector<SdpVideoFormat> SupportedNvDecoderCodecs() {
  std::vector<SdpVideoFormat> supportedFormats = {
      // Constrained Baseline Profile does not support NvDecoder, but WebRTC
      // uses this profile by default,
      // so it must be returned in this method.
      CreateH264Format(webrtc::H264Profile::kProfileConstrainedBaseline,
                       webrtc::H264Level::kLevel5_1, "1"),
      CreateH264Format(webrtc::H264Profile::kProfileBaseline,
                       webrtc::H264Level::kLevel5_1, "1"),
      CreateH264Format(webrtc::H264Profile::kProfileHigh,
                       webrtc::H264Level::kLevel5_1, "1"),
      CreateH264Format(webrtc::H264Profile::kProfileMain,
                       webrtc::H264Level::kLevel5_1, "1"),
      SdpVideoFormat("H265"),
      SdpVideoFormat("HEVC"),
  };

  for (auto& format : supportedFormats) {
    format.parameters.emplace(kSdpKeyNameCodecImpl, kCodecName);
  }

  return supportedFormats;
}

NvidiaVideoDecoderFactory::NvidiaVideoDecoderFactory() {
  if (IsNvdecDisabledByEnv()) {
    LogNvdecDisabledByEnv();
    return;
  }

  // Semaphore patch: list formats from files, and make no CUDA context until a decoder is
  // actually created (Create does that).
  if (!livekit_ffi::NvdecLikely()) {
    RTC_LOG(LS_INFO) << "NvidiaVideoDecoderFactory created without NVDEC "
                        "support because the driver's libraries are unavailable.";
    return;
  }

  supported_formats_ = SupportedNvDecoderCodecs();
  RTC_LOG(LS_INFO) << "NvidiaVideoDecoderFactory created with "
                   << supported_formats_.size() << " supported formats.";
}

bool NvidiaVideoDecoderFactory::IsSupported() {
  if (IsNvdecDisabledByEnv()) {
    LogNvdecDisabledByEnv();
    return false;
  }

  // Semaphore patch: files only, no cuInit at call start. Create makes the context.
  if (!livekit_ffi::NvdecLikely()) {
    RTC_LOG(LS_WARNING) << "NVDEC's driver libraries are not available.";
    return false;
  }

  RTC_LOG(LS_INFO) << "Nvidia Decoder is supported.";
  return true;
}

std::unique_ptr<VideoDecoder> NvidiaVideoDecoderFactory::Create(
    const Environment& env,
    const SdpVideoFormat& format) {
  // Check if the requested format is supported.
  for (const auto& supported_format : supported_formats_) {
    if (format.IsSameCodec(supported_format)) {
      // Semaphore patch: the decoder takes the reference, the factory holds none. A context
      // that cannot start means no decoder: the caller falls back to software for H264.
      auto* ctx = livekit_ffi::CudaContext::GetInstance();
      if (!ctx->Initialize()) {
        RTC_LOG(LS_ERROR) << "Failed to initialize CUDA context.";
        return nullptr;
      }
      if (format.name == "H264") {
        RTC_LOG(LS_INFO) << "Using NVIDIA HW decoder (NVDEC) for H264";
        return std::make_unique<CudaReferencedDecoder>(
            ctx, std::make_unique<NvidiaH264DecoderImpl>(ctx->GetContext()));
      }
      if (format.name == "H265" || format.name == "HEVC") {
        RTC_LOG(LS_INFO) << "Using NVIDIA HW decoder (NVDEC) for H265/HEVC";
        return std::make_unique<CudaReferencedDecoder>(
            ctx, std::make_unique<NvidiaH265DecoderImpl>(ctx->GetContext()));
      }
      ctx->Shutdown();
      return nullptr;
    }
  }
  return nullptr;
}

std::vector<SdpVideoFormat> NvidiaVideoDecoderFactory::GetSupportedFormats()
    const {
  return supported_formats_;
}

}  // namespace webrtc
