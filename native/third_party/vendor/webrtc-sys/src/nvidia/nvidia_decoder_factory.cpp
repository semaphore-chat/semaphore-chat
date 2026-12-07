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

NvidiaVideoDecoderFactory::NvidiaVideoDecoderFactory()
    : cu_context_(nullptr) {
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

NvidiaVideoDecoderFactory::~NvidiaVideoDecoderFactory() {
  if (cu_context_) {
    // This ownership model relies on WebRTC releasing decoders before their
    // owning factory, so the factory lifetime bounds this context reference.
    RTC_LOG(LS_INFO) << "NvidiaVideoDecoderFactory destroyed; releasing CUDA "
                        "context.";
    cu_context_->Shutdown();
    cu_context_ = nullptr;
  }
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
      // If the format is supported, create and return the decoder.
      if (!cu_context_) {
        auto* ctx = livekit_ffi::CudaContext::GetInstance();
        if (!ctx->Initialize()) {
          RTC_LOG(LS_ERROR) << "Failed to initialize CUDA context.";
          return nullptr;
        }
        cu_context_ = ctx;
      }
      if (format.name == "H264") {
        RTC_LOG(LS_INFO) << "Using NVIDIA HW decoder (NVDEC) for H264";
        return std::make_unique<NvidiaH264DecoderImpl>(cu_context_->GetContext());
      }
      if (format.name == "H265" || format.name == "HEVC") {
        RTC_LOG(LS_INFO) << "Using NVIDIA HW decoder (NVDEC) for H265/HEVC";
        return std::make_unique<NvidiaH265DecoderImpl>(cu_context_->GetContext());
      }
    }
  }
  return nullptr;
}

std::vector<SdpVideoFormat> NvidiaVideoDecoderFactory::GetSupportedFormats()
    const {
  return supported_formats_;
}

}  // namespace webrtc
