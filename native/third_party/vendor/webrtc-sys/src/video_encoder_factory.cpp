/*
 * Copyright 2025 LiveKit, Inc.
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

#include "livekit/video_encoder_factory.h"

#include <algorithm>
#include <atomic>
#include <cctype>
#include <cstdlib>
#include <deque>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <utility>

#include "api/environment/environment_factory.h"
#include "api/video/video_frame.h"
#include "api/video_codecs/sdp_video_format.h"
#include "api/video_codecs/video_encoder.h"
#include "api/video_codecs/video_encoder_factory_template.h"
#include "livekit/encoded_video_frame_buffer.h"
#include "livekit/diagnostics.h"
#include "livekit/objc_video_factory.h"
#include "livekit/passthrough_video_encoder.h"
#include "livekit/webrtc.h"
#include "media/base/media_constants.h"
#include "media/engine/simulcast_encoder_adapter.h"
#include "modules/video_coding/include/video_error_codes.h"
#include "rtc_base/logging.h"
#include "rtc_base/synchronization/mutex.h"
#include "rtc_base/time_utils.h"
#include "rust/cxx.h"
// Semaphore patch: the encoded-frame tap.
#include "webrtc-sys/src/encoder_tap.rs.h"

// Semaphore patch: the software encoders are libvpx VP8 and Cisco's OpenH264 binary, loaded at
// runtime (src/openh264). The template lists VP8 only: listing libwebrtc's OpenH264, libaom AV1
// and VP9 adapters links their encoders (3.8 MB), and the OpenH264 compiled into the prebuilt
// libwebrtc is not Cisco's binary, so it must never be linked. Decoders are untouched.
#include "api/video_codecs/video_encoder_factory_template_libvpx_vp8_adapter.h"
#include "openh264/openh264_encoder.h"

#ifdef WEBRTC_ANDROID
#include "livekit/android.h"
#endif

#if defined(USE_NVIDIA_VIDEO_CODEC)
#include "nvidia/nvidia_encoder_factory.h"
#endif

#if defined(USE_VAAPI_VIDEO_CODEC)
#include "vaapi/vaapi_display_drm.h"
#include "vaapi/vaapi_encoder_factory.h"
#endif

#if defined(USE_JETSON_VIDEO_CODEC)
#include "jetson/jetson_encoder_factory.h"
#endif

#if defined(WEBRTC_WIN)
#include "mediafoundation/mediafoundation_common.h"
#include "mediafoundation/mediafoundation_encoder_factory.h"
#endif

namespace livekit_ffi {

namespace {

constexpr char kBackendParameter[] = "x-livekit-video-encoder-backend";
// A tapped encoder's top layer is asked for a keyframe this often, and again
// sooner while the tap waits for one that has not come: after 1 s, then 2 s.
constexpr int64_t kTapKeyframeIntervalUs = 4000000;
constexpr int64_t kTapKeyframeRetryUs = 1000000;
constexpr char kPreferredHwEncoderEnv[] = "LIVEKIT_PREFERRED_HW_ENCODER";

// Semaphore patch: the encoder diagnostic ring (see livekit/diagnostics.h).
// Bounded so a long call cannot grow it; the oldest lines go first.
constexpr size_t kMaxDiagnostics = 512;
std::mutex g_diagnostics_mutex;
std::deque<std::string> g_diagnostics;

/// A format as "H264(profile-level-id=42e01f;packetization-mode=1;...)".
std::string DescribeFormat(const webrtc::SdpVideoFormat& format) {
  if (format.parameters.empty()) {
    return format.name;
  }
  std::string text = format.name + "(";
  bool first = true;
  for (const auto& parameter : format.parameters) {
    if (!first) {
      text += ";";
    }
    first = false;
    text += parameter.first + "=" + parameter.second;
  }
  return text + ")";
}

std::string DescribeFormats(
    const std::vector<webrtc::SdpVideoFormat>& formats) {
  if (formats.empty()) {
    return "none";
  }
  std::string text;
  for (const auto& format : formats) {
    if (!text.empty()) {
      text += ", ";
    }
    text += DescribeFormat(format);
  }
  return text;
}

/// One diagnostic line never contains a newline: a probe report is several.
std::string OneLine(std::string text) {
  for (char& c : text) {
    if (c == '\n' || c == '\r') {
      c = ' ';
    }
  }
  return text;
}

/// Semaphore patch: one line per backend considered, what it listed and why.
void RecordBackend(const char* name, bool listed, const std::string& why) {
  EncoderDiagnostic(std::string("encoder backend ") + name + ": " +
                    (listed ? "listed" : "not listed") +
                    (why.empty() ? "" : " (" + OneLine(why) + ")"));
}

enum class PreferredHwEncoder {
  kNvenc,
  kVaapi,
};

struct PreferredHwEncoderConfig {
  PreferredHwEncoder encoder = PreferredHwEncoder::kNvenc;
  bool explicitly_set = false;
};

PreferredHwEncoderConfig GetPreferredHwEncoderConfig() {
  const char* preferred_encoder = std::getenv(kPreferredHwEncoderEnv);
  if (!preferred_encoder) {
    return {};
  }

  std::string_view preferred_encoder_view(preferred_encoder);
  if (preferred_encoder_view == "nvenc") {
    return {PreferredHwEncoder::kNvenc, true};
  }
  if (preferred_encoder_view == "vaapi") {
    return {PreferredHwEncoder::kVaapi, true};
  }

  RTC_LOG(LS_WARNING) << "Ignoring invalid LIVEKIT_PREFERRED_HW_ENCODER=\""
                      << preferred_encoder
                      << "\"; expected \"nvenc\" or \"vaapi\".";
  return {};
}

const char* BackendName(VideoEncoderBackend backend) {
  switch (backend) {
    case VideoEncoderBackend::Auto:
      return "auto";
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
  }
}

std::optional<VideoEncoderBackend> BackendFromFormat(
    const webrtc::SdpVideoFormat& format) {
  auto it = format.parameters.find(kBackendParameter);
  if (it == format.parameters.end()) {
    return std::nullopt;
  }

  if (it->second == BackendName(VideoEncoderBackend::Software)) {
    return VideoEncoderBackend::Software;
  }
  if (it->second == BackendName(VideoEncoderBackend::Hardware)) {
    return VideoEncoderBackend::Hardware;
  }
  if (it->second == BackendName(VideoEncoderBackend::Nvenc)) {
    return VideoEncoderBackend::Nvenc;
  }
  if (it->second == BackendName(VideoEncoderBackend::Vaapi)) {
    return VideoEncoderBackend::Vaapi;
  }
  if (it->second == BackendName(VideoEncoderBackend::VideoToolbox)) {
    return VideoEncoderBackend::VideoToolbox;
  }
  if (it->second == BackendName(VideoEncoderBackend::PreEncoded)) {
    return VideoEncoderBackend::PreEncoded;
  }

  return std::nullopt;
}

webrtc::SdpVideoFormat StripBackendParameter(
    const webrtc::SdpVideoFormat& format) {
  webrtc::SdpVideoFormat stripped = format;
  stripped.parameters.erase(kBackendParameter);
  stripped.parameters.erase(kEncoderTapParameter);
  return stripped;
}

webrtc::SdpVideoFormat WithBackend(
    const webrtc::SdpVideoFormat& format,
    VideoEncoderBackend backend) {
  webrtc::SdpVideoFormat tagged = format;
  tagged.parameters[kBackendParameter] = BackendName(backend);
  return tagged;
}

bool IsSpecificHardwareBackend(VideoEncoderBackend backend) {
  return backend == VideoEncoderBackend::Nvenc ||
         backend == VideoEncoderBackend::Vaapi ||
         backend == VideoEncoderBackend::VideoToolbox;
}

bool BackendMatches(VideoEncoderBackend requested, VideoEncoderBackend actual) {
  return requested == actual ||
         (requested == VideoEncoderBackend::Hardware &&
          (actual == VideoEncoderBackend::Hardware ||
           IsSpecificHardwareBackend(actual)));
}

bool IsAutomaticFallbackBackend(VideoEncoderBackend backend) {
  return backend != VideoEncoderBackend::PreEncoded;
}

bool EqualsIgnoreAsciiCase(std::string_view a, std::string_view b) {
  return a.size() == b.size() &&
         std::equal(a.begin(), a.end(), b.begin(), [](char x, char y) {
           return std::tolower(static_cast<unsigned char>(x)) ==
                  std::tolower(static_cast<unsigned char>(y));
         });
}

bool IsSameCodecName(std::string_view a, std::string_view b) {
  if (EqualsIgnoreAsciiCase(a, b)) {
    return true;
  }
  auto is_h265 = [](std::string_view name) {
    return EqualsIgnoreAsciiCase(name, "H265") ||
           EqualsIgnoreAsciiCase(name, "HEVC");
  };
  return is_h265(a) && is_h265(b);
}

// The pass-through backend forwards pre-encoded bytes, so SDP profile
// parameters do not constrain it: match it by codec name only. Real
// encoder backends keep exact profile matching.
bool FormatSupportedByBackendFactory(VideoEncoderBackend backend,
                                     const webrtc::SdpVideoFormat& supported,
                                     const webrtc::SdpVideoFormat& requested) {
  if (backend == VideoEncoderBackend::PreEncoded) {
    return IsSameCodecName(supported.name, requested.name);
  }
  return supported.IsSameCodec(requested);
}

void AddBackendFactory(
    std::vector<VideoEncoderBackendFactory>& factories,
    VideoEncoderBackend backend,
    std::unique_ptr<webrtc::VideoEncoderFactory> factory) {
  factories.push_back(VideoEncoderBackendFactory{backend, std::move(factory)});
}

// Semaphore patch: the Windows H.264 encoder. Registered as the generic
// "hardware" backend: Media Foundation wraps NVENC, AMF and Quick Sync the same
// way, and Microsoft's software MFT is the fallback when no GPU encoder is
// installed. Registered whenever the encoder is compiled in, not only when an
// MFT enumerates right now: the backend list is fixed when the
// PeerConnectionFactory is made, and the formats it lists must follow the
// machine afterwards (GetSupportedFormats asks MFTEnumEx). Nothing is
// activated here.
void AddMediaFoundationFactory(
    std::vector<VideoEncoderBackendFactory>& factories) {
#if defined(WEBRTC_WIN)
  AddBackendFactory(
      factories,
      VideoEncoderBackend::Hardware,
      std::make_unique<webrtc::MediaFoundationVideoEncoderFactory>());

  const auto enumerated = livekit_ffi::mediafoundation::Enumerated();
  const auto probe = livekit_ffi::mediafoundation::ProbeState();
  std::string why;
  if (enumerated.available) {
    // Every MFT enumeration found, hardware ones with the adapter they run on
    // (and its LUID), then software: which MFT and which GPU the encoder picks
    // is the first thing to check in a voice log when a share leaves H.264.
    why = "registry only, nothing activated: " + enumerated.devices;
  } else {
    why = "no H.264 encoder MFT in the registry";
  }
  if (probe.probed) {
    why += probe.available
               ? std::string("; probe used ") +
                     (probe.hardware ? "hardware \"" : "software \"") +
                     probe.encoder + "\""
               : std::string("; probe found none: ") + probe.report;
  }
  RecordBackend("Media Foundation", enumerated.available, why);
#else
  (void)factories;
  RecordBackend("Media Foundation", false, "Windows only");
#endif
}

void AddJetsonFactory(
    std::vector<VideoEncoderBackendFactory>& factories) {
#if defined(USE_JETSON_VIDEO_CODEC)
  if (webrtc::JetsonVideoEncoderFactory::IsSupported()) {
    AddBackendFactory(
        factories,
        VideoEncoderBackend::Hardware,
        std::make_unique<webrtc::JetsonVideoEncoderFactory>());
    RecordBackend("Jetson", true, "NVIDIA Jetson MMAPI");
    return;
  }
  RecordBackend("Jetson", false, "no MMAPI encoder on this Jetson");
#else
  (void)factories;
#endif
}

void AddNvencFactory(
    std::vector<VideoEncoderBackendFactory>& factories,
    bool preferred) {
#if defined(USE_NVIDIA_VIDEO_CODEC)
  if (webrtc::NvidiaVideoEncoderFactory::IsSupported()) {
    AddBackendFactory(
        factories,
        VideoEncoderBackend::Nvenc,
        std::make_unique<webrtc::NvidiaVideoEncoderFactory>());
    RecordBackend("NVENC", true, "libnvidia-encode and an NVIDIA GPU");
    return;
  }

  RecordBackend("NVENC", false, "no usable NVENC encoder (driver or GPU)");
  if (preferred) {
    RTC_LOG(LS_WARNING)
        << "LIVEKIT_PREFERRED_HW_ENCODER=nvenc requested, but NVENC "
           "is unavailable; falling back to other encoders.";
  }
#else
  (void)factories;
  RecordBackend("NVENC", false, "not compiled into this build");
  if (preferred) {
    RTC_LOG(LS_WARNING)
        << "LIVEKIT_PREFERRED_HW_ENCODER=nvenc requested, but NVENC support "
           "is not compiled in; falling back to other encoders.";
  }
#endif
}

void AddVaapiFactory(
    std::vector<VideoEncoderBackendFactory>& factories,
    bool preferred) {
#if defined(USE_VAAPI_VIDEO_CODEC)
  // Semaphore patch: added without probing, so a call's start never opens a
  // VA display. The factory lists nothing until `ProbeVaapi` (a screen
  // share's start) finds an encoder.
  (void)preferred;
  AddBackendFactory(factories, VideoEncoderBackend::Vaapi,
                    std::make_unique<webrtc::VAAPIVideoEncoderFactory>());
  const auto formats = factories.back().factory->GetSupportedFormats();
  std::string reason;
  const bool likely = livekit_ffi::VaapiLikely(&reason);
  const auto probe = livekit_ffi::VaapiProbeState();
  std::string why = formats.empty()
                        ? std::string("no usable render node: ") + reason
                        : DescribeFormats(formats);
  if (probe.state != livekit_ffi::VaapiState::kNotProbed) {
    why += std::string("; probe ") +
           (probe.state == livekit_ffi::VaapiState::kAvailable
                ? "found " + probe.device
                : "found none: " + probe.report);
  } else if (!likely) {
    why += "; files only, nothing opened";
  }
  RecordBackend("VA-API", !formats.empty(), why);
#else
  (void)factories;
  RecordBackend("VA-API", false, "not compiled into this build");
  if (preferred) {
    RTC_LOG(LS_WARNING)
        << "LIVEKIT_PREFERRED_HW_ENCODER=vaapi requested, but VAAPI support "
           "is not compiled in; falling back to other encoders.";
  }
#endif
}

}  // namespace

// Semaphore patch: the app's encoder diagnostics (see livekit/diagnostics.h).
void EncoderDiagnostic(const std::string& line) {
  std::lock_guard<std::mutex> lock(g_diagnostics_mutex);
  if (g_diagnostics.size() >= kMaxDiagnostics) {
    g_diagnostics.pop_front();
  }
  g_diagnostics.push_back(line);
}

rust::Vec<rust::String> take_encoder_diagnostics() {
  std::lock_guard<std::mutex> lock(g_diagnostics_mutex);
  rust::Vec<rust::String> lines;
  for (const auto& line : g_diagnostics) {
    lines.push_back(rust::String(line));
  }
  g_diagnostics.clear();
  return lines;
}

// Semaphore patch: the software backend, see the include above. VP8 from libvpx, and H264 from
// the runtime OpenH264 while a library is loaded (it lists nothing otherwise).
using Vp8Factory =
    webrtc::VideoEncoderFactoryTemplate<webrtc::LibvpxVp8EncoderTemplateAdapter>;

class Factory : public webrtc::VideoEncoderFactory {
 public:
  std::vector<webrtc::SdpVideoFormat> GetSupportedFormats() const override {
    std::vector<webrtc::SdpVideoFormat> formats =
        Vp8Factory().GetSupportedFormats();
    for (auto& format : OpenH264EncoderFactory().GetSupportedFormats()) {
      formats.push_back(std::move(format));
    }
    return formats;
  }

  std::vector<webrtc::SdpVideoFormat> GetImplementations() const override {
    std::vector<webrtc::SdpVideoFormat> formats =
        Vp8Factory().GetImplementations();
    for (auto& format : OpenH264EncoderFactory().GetImplementations()) {
      formats.push_back(std::move(format));
    }
    return formats;
  }

  CodecSupport QueryCodecSupport(
      const webrtc::SdpVideoFormat& format,
      std::optional<std::string> scalability_mode) const override {
    if (EqualsIgnoreAsciiCase(format.name, "H264")) {
      const bool loaded = !OpenH264EncoderFactory().GetSupportedFormats().empty();
      return CodecSupport{
          .is_supported = loaded && format.IsSameCodec(OpenH264Format()) &&
                          (!scalability_mode || *scalability_mode == "L1T1")};
    }
    return Vp8Factory().QueryCodecSupport(format, scalability_mode);
  }

  std::unique_ptr<webrtc::VideoEncoder> Create(
      const webrtc::Environment& env,
      const webrtc::SdpVideoFormat& format) override {
    if (EqualsIgnoreAsciiCase(format.name, "H264")) {
      return OpenH264EncoderFactory().Create(env, format);
    }
    return Vp8Factory().Create(env, format);
  }
};

// Semaphore patch: the SimulcastEncoderAdapter's per-layer fallback. When a hardware encoder
// produces H264, each layer's encoder is wrapped so that one failing to start or asking for
// software (a GPU's session limit, a driver error) carries on with OpenH264 instead of failing
// the track.
class SoftwareH264FallbackFactory : public webrtc::VideoEncoderFactory {
 public:
  std::vector<webrtc::SdpVideoFormat> GetSupportedFormats() const override {
    return OpenH264EncoderFactory().GetSupportedFormats();
  }

  std::unique_ptr<webrtc::VideoEncoder> Create(
      const webrtc::Environment& env,
      const webrtc::SdpVideoFormat& format) override {
    return OpenH264EncoderFactory().Create(env, StripBackendParameter(format));
  }
};

rust::Vec<VideoEncoderBackend> video_encoder_backend_list() {
  rust::Vec<VideoEncoderBackend> backends;
  backends.push_back(VideoEncoderBackend::Auto);
  backends.push_back(VideoEncoderBackend::Software);
  backends.push_back(VideoEncoderBackend::PreEncoded);

  bool has_hardware_backend = false;
  bool hardware_backend_listed = false;

#ifdef __APPLE__
  backends.push_back(VideoEncoderBackend::VideoToolbox);
  has_hardware_backend = true;
#endif

#ifdef WEBRTC_ANDROID
  backends.push_back(VideoEncoderBackend::Hardware);
  has_hardware_backend = true;
  hardware_backend_listed = true;
#endif

#if defined(USE_JETSON_VIDEO_CODEC)
  if (webrtc::JetsonVideoEncoderFactory::IsSupported()) {
    has_hardware_backend = true;
  }
#endif

#if defined(USE_NVIDIA_VIDEO_CODEC)
  if (webrtc::NvidiaVideoEncoderFactory::IsSupported()) {
    backends.push_back(VideoEncoderBackend::Nvenc);
    has_hardware_backend = true;
  }
#endif

#if defined(USE_VAAPI_VIDEO_CODEC)
  if (webrtc::VAAPIVideoEncoderFactory::IsSupported()) {
    backends.push_back(VideoEncoderBackend::Vaapi);
    has_hardware_backend = true;
  }
#endif

#if defined(WEBRTC_WIN)
  // Media Foundation has no backend name of its own: it is "hardware" (and
  // Microsoft's software MFT is what is left when no GPU one exists).
  if (webrtc::MediaFoundationVideoEncoderFactory::IsSupported()) {
    has_hardware_backend = true;
  }
#endif

  if (has_hardware_backend && !hardware_backend_listed) {
    backends.push_back(VideoEncoderBackend::Hardware);
  }

  return backends;
}

VideoEncoderFactory::InternalFactory::InternalFactory() {
  AddBackendFactory(
      factories_,
      VideoEncoderBackend::PreEncoded,
      std::make_unique<livekit_ffi::PassthroughVideoEncoderFactory>());

#ifdef __APPLE__
  AddBackendFactory(
      factories_,
      VideoEncoderBackend::VideoToolbox,
      livekit_ffi::CreateObjCVideoEncoderFactory());
  RecordBackend("VideoToolbox", true, "always available on macOS");
#endif

#ifdef WEBRTC_ANDROID
  AddBackendFactory(
      factories_,
      VideoEncoderBackend::Hardware,
      CreateAndroidVideoEncoderFactory());
  RecordBackend("Android hardware", true, "MediaCodec");
#endif

  AddJetsonFactory(factories_);
  AddMediaFoundationFactory(factories_);

  const PreferredHwEncoderConfig preferred_hw_encoder =
      GetPreferredHwEncoderConfig();
  if (preferred_hw_encoder.encoder == PreferredHwEncoder::kVaapi) {
    AddVaapiFactory(factories_, preferred_hw_encoder.explicitly_set);
    AddNvencFactory(factories_, false);
  } else {
    AddNvencFactory(factories_, preferred_hw_encoder.explicitly_set);
    AddVaapiFactory(factories_, false);
  }

  // Semaphore patch: the software backend, and then everything this factory
  // will advertise, with full fmtp. The app writes these to its voice log, so
  // a real machine's negotiation is explainable without another round trip.
  const auto software = Factory().GetSupportedFormats();
  RecordBackend("software", true,
                DescribeFormats(software) +
                    (OpenH264EncoderFactory().GetSupportedFormats().empty()
                         ? std::string("; Cisco OpenH264 not loaded")
                         : std::string("; Cisco OpenH264 loaded")));
  EncoderDiagnostic("encoder factory formats: " +
                    DescribeFormats(GetSupportedFormats()));
}

std::vector<webrtc::SdpVideoFormat>
VideoEncoderFactory::InternalFactory::GetSupportedFormats() const {
  std::vector<webrtc::SdpVideoFormat> formats = Factory().GetSupportedFormats();

  for (const auto& backend_factory : factories_) {
    if (backend_factory.backend == VideoEncoderBackend::PreEncoded) {
      continue;
    }
    // Semaphore patch: skip exact duplicates. With OpenH264 loaded, the
    // software backend and a hardware one (VideoToolbox, NVENC) can list the
    // same H264 format, and each entry would get its own payload type.
    for (auto& format : backend_factory.factory->GetSupportedFormats()) {
      if (std::find(formats.begin(), formats.end(), format) == formats.end()) {
        formats.push_back(std::move(format));
      }
    }
  }

  // Pre-encoded publishing forwards access units the application already
  // encoded, so it must not depend on this host having a real encoder for
  // the codec (e.g. H265 on a Linux box without a hardware encoder). Make
  // every pass-through codec negotiable by adding one entry for each codec
  // no real encoder listed. The pass-through matches by codec name at
  // Create(), so the real encoder's own entry serves it when one exists. A
  // raw sender is kept off a codec no real encoder implements by the Rust
  // publish path, which picks its codec from BackendCodecs(), and otherwise
  // by the encoder fallback described in GetImplementations().
  for (const auto& backend_factory : factories_) {
    if (backend_factory.backend != VideoEncoderBackend::PreEncoded) {
      continue;
    }
    for (const auto& format : backend_factory.factory->GetSupportedFormats()) {
      const bool codec_listed =
          std::any_of(formats.begin(), formats.end(),
                      [&](const webrtc::SdpVideoFormat& existing) {
                        return IsSameCodecName(existing.name, format.name);
                      });
      if (!codec_listed) {
        formats.push_back(format);
      }
    }
  }
  return formats;
}

std::vector<std::string> VideoEncoderFactory::InternalFactory::BackendCodecs(
    VideoEncoderBackend backend) const {
  std::vector<std::string> codecs;
  auto add_formats = [&](const std::vector<webrtc::SdpVideoFormat>& formats) {
    for (const auto& format : formats) {
      // Report one canonical name per codec; HEVC is an alias of H265.
      std::string name = format.name;
      if (IsSameCodecName(name, "H265")) {
        name = "H265";
      }
      const bool listed = std::any_of(codecs.begin(), codecs.end(),
                                      [&](const std::string& existing) {
                                        return IsSameCodecName(existing, name);
                                      });
      if (!listed) {
        codecs.push_back(std::move(name));
      }
    }
  };

  switch (backend) {
    case VideoEncoderBackend::PreEncoded:
      for (const auto& backend_factory : factories_) {
        if (backend_factory.backend == VideoEncoderBackend::PreEncoded) {
          add_formats(backend_factory.factory->GetSupportedFormats());
        }
      }
      break;
    case VideoEncoderBackend::Software:
      add_formats(Factory().GetSupportedFormats());
      break;
    case VideoEncoderBackend::Auto:
      // Everything a real encoder on this host can produce: the set Create()
      // falls back to when a requested backend is unavailable.
      for (const auto& backend_factory : factories_) {
        if (IsAutomaticFallbackBackend(backend_factory.backend)) {
          add_formats(backend_factory.factory->GetSupportedFormats());
        }
      }
      add_formats(Factory().GetSupportedFormats());
      break;
    default:
      for (const auto& backend_factory : factories_) {
        if (BackendMatches(backend, backend_factory.backend)) {
          add_formats(backend_factory.factory->GetSupportedFormats());
        }
      }
      break;
  }
  return codecs;
}

std::vector<webrtc::SdpVideoFormat>
VideoEncoderFactory::InternalFactory::GetImplementations() const {
  std::vector<webrtc::SdpVideoFormat> formats;
  for (const auto& backend_factory : factories_) {
    if (backend_factory.backend == VideoEncoderBackend::PreEncoded) {
      continue;
    }
    for (const auto& format : backend_factory.factory->GetImplementations()) {
      formats.push_back(WithBackend(format, backend_factory.backend));
      if (IsSpecificHardwareBackend(backend_factory.backend)) {
        formats.push_back(WithBackend(format, VideoEncoderBackend::Hardware));
      }
    }
  }

  for (const auto& format : Factory().GetImplementations()) {
    formats.push_back(WithBackend(format, VideoEncoderBackend::Software));
  }

  // libwebrtc only sends a negotiated codec that appears here, so a codec
  // only the pass-through implements must be listed too, or a pre-encoded
  // sender fails with "No video codecs in common". List it last and
  // untagged: real encoders keep priority for every codec they cover, and a
  // raw sender that still lands on it fails encoder creation (Create() never
  // falls back to the pass-through), letting libwebrtc switch to another
  // negotiated codec. A pre-encoded sender's selector moves it onto the
  // pass-through backend instead.
  const size_t real_format_count = formats.size();
  for (const auto& backend_factory : factories_) {
    if (backend_factory.backend != VideoEncoderBackend::PreEncoded) {
      continue;
    }
    for (const auto& format : backend_factory.factory->GetImplementations()) {
      const bool codec_implemented = std::any_of(
          formats.begin(), formats.begin() + real_format_count,
          [&](const webrtc::SdpVideoFormat& existing) {
            return IsSameCodecName(existing.name, format.name);
          });
      if (!codec_implemented) {
        formats.push_back(format);
      }
    }
  }

  return formats;
}

VideoEncoderFactory::CodecSupport
VideoEncoderFactory::InternalFactory::QueryCodecSupport(
    const webrtc::SdpVideoFormat& format,
    std::optional<std::string> scalability_mode) const {
  auto requested_backend = BackendFromFormat(format);
  auto stripped_format = StripBackendParameter(format);
  if (requested_backend == VideoEncoderBackend::Software) {
    auto original_format =
        webrtc::FuzzyMatchSdpVideoFormat(Factory().GetSupportedFormats(),
                                         stripped_format);
    auto support =
        original_format
            ? Factory().QueryCodecSupport(*original_format, scalability_mode)
            : webrtc::VideoEncoderFactory::CodecSupport{.is_supported = false};
    if (support.is_supported) {
      return support;
    }
  } else if (requested_backend &&
             *requested_backend != VideoEncoderBackend::Software &&
             *requested_backend != VideoEncoderBackend::Auto) {
    for (const auto& backend_factory : factories_) {
      if (!BackendMatches(*requested_backend, backend_factory.backend)) {
        continue;
      }

      for (const auto& supported_format :
           backend_factory.factory->GetSupportedFormats()) {
        if (FormatSupportedByBackendFactory(backend_factory.backend,
                                            supported_format,
                                            stripped_format)) {
          return webrtc::VideoEncoderFactory::CodecSupport{
              .is_supported = true,
              .is_power_efficient = true,
          };
        }
      }
    }
  }

  auto original_format =
      webrtc::FuzzyMatchSdpVideoFormat(Factory().GetSupportedFormats(),
                                       stripped_format);
  auto support =
      original_format
          ? Factory().QueryCodecSupport(*original_format, scalability_mode)
          : webrtc::VideoEncoderFactory::CodecSupport{.is_supported = false};
  if (support.is_supported) {
    return support;
  }

  for (const auto& backend_factory : factories_) {
    if (!IsAutomaticFallbackBackend(backend_factory.backend)) {
      continue;
    }
    for (const auto& supported_format :
         backend_factory.factory->GetSupportedFormats()) {
      if (stripped_format.IsSameCodec(supported_format)) {
        return webrtc::VideoEncoderFactory::CodecSupport{
            .is_supported = true,
            .is_power_efficient = true,
        };
      }
    }
  }

  return support;
}

std::unique_ptr<webrtc::VideoEncoder>
VideoEncoderFactory::InternalFactory::Create(
    const webrtc::Environment& env,
    const webrtc::SdpVideoFormat& format) {
  auto requested_backend = BackendFromFormat(format);
  auto stripped_format = StripBackendParameter(format);
  bool requested_backend_unavailable = false;

  // Semaphore patch: the Video encoder setting's pick reaches the factory as
  // a backend tag. Record it, so the voice log says what was asked for and
  // whether the fallback below had to take over.
  if (requested_backend && *requested_backend != VideoEncoderBackend::Auto &&
      *requested_backend != VideoEncoderBackend::PreEncoded) {
    EncoderDiagnostic(std::string("encoder preference: requested ") +
                      BackendName(*requested_backend) + " for " +
                      stripped_format.name);
  }

  if (requested_backend == VideoEncoderBackend::Software) {
    auto original_format =
        webrtc::FuzzyMatchSdpVideoFormat(Factory().GetSupportedFormats(),
                                         stripped_format);
    if (original_format) {
      // Semaphore patch: the negotiated format, not the factory's advertised
      // one, so the encoder sees the SDP's profile-level-id (its H.264 level).
      auto encoder = Factory().Create(env, stripped_format);
      if (encoder) {
        return encoder;
      }
    }
    requested_backend_unavailable = true;
  } else if (requested_backend &&
             *requested_backend != VideoEncoderBackend::Auto) {
    for (const auto& backend_factory : factories_) {
      if (!BackendMatches(*requested_backend, backend_factory.backend)) {
        continue;
      }

      for (const auto& supported_format :
           backend_factory.factory->GetSupportedFormats()) {
        if (FormatSupportedByBackendFactory(backend_factory.backend,
                                            supported_format,
                                            stripped_format)) {
          auto encoder = backend_factory.factory->Create(env, stripped_format);
          if (encoder) {
            return encoder;
          }
        }
      }
    }

    // A real encoder cannot consume the pre-encoded native frame buffers
    // this session produces, so falling back would yield a silently broken
    // sender. Fail loudly instead.
    if (*requested_backend == VideoEncoderBackend::PreEncoded) {
      RTC_LOG(LS_ERROR)
          << "Pre-encoded pass-through encoder is unavailable for "
          << stripped_format.name
          << "; refusing to fall back to a real encoder.";
      return nullptr;
    }

    requested_backend_unavailable = true;
  }

  if (requested_backend_unavailable) {
    RTC_LOG(LS_WARNING) << "Requested video encoder backend "
                        << BackendName(*requested_backend)
                        << " is unavailable for " << stripped_format.name
                        << "; falling back to another compatible encoder.";
  }

  for (const auto& backend_factory : factories_) {
    if (!IsAutomaticFallbackBackend(backend_factory.backend)) {
      continue;
    }
    for (const auto& supported_format :
         backend_factory.factory->GetSupportedFormats()) {
      if (!supported_format.IsSameCodec(stripped_format))
        continue;
      // A backend can list a codec and still fail to make it (VA-API listed
      // from files, then the probe or the context failed): try the next one,
      // and the software factory last.
      if (auto encoder = backend_factory.factory->Create(env, stripped_format))
        return encoder;
      RTC_LOG(LS_WARNING) << BackendName(backend_factory.backend)
                          << " could not create a " << stripped_format.name
                          << " encoder; trying the next backend.";
      break;
    }
  }

  auto original_format =
      webrtc::FuzzyMatchSdpVideoFormat(Factory().GetSupportedFormats(),
                                       stripped_format);

  if (original_format) {
    // Semaphore patch: as above, with the negotiated format.
    return Factory().Create(env, stripped_format);
  }

  RTC_LOG(LS_ERROR) << "No VideoEncoder found for " << stripped_format.name;
  return nullptr;
}

VideoEncoderFactory::VideoEncoderFactory() {
  internal_factory_ = std::make_unique<InternalFactory>();
  software_fallback_factory_ = std::make_unique<SoftwareH264FallbackFactory>();
}

// Semaphore patch: whether Create() picks a hardware backend for this H264
// format, the case the per-layer software fallback is for.
bool VideoEncoderFactory::InternalFactory::UsesHardwareEncoder(
    const webrtc::SdpVideoFormat& format) const {
  if (!EqualsIgnoreAsciiCase(format.name, "H264")) {
    return false;
  }
  auto requested_backend = BackendFromFormat(format);
  if (requested_backend == VideoEncoderBackend::Software ||
      requested_backend == VideoEncoderBackend::PreEncoded) {
    return false;
  }
  auto stripped_format = StripBackendParameter(format);
  for (const auto& backend_factory : factories_) {
    if (!IsAutomaticFallbackBackend(backend_factory.backend)) {
      continue;
    }
    for (const auto& supported_format :
         backend_factory.factory->GetSupportedFormats()) {
      if (supported_format.IsSameCodec(stripped_format)) {
        return true;
      }
    }
  }
  return false;
}

std::vector<webrtc::SdpVideoFormat> VideoEncoderFactory::GetSupportedFormats()
    const {
  return internal_factory_->GetSupportedFormats();
}

std::vector<std::string> VideoEncoderFactory::BackendCodecs(
    VideoEncoderBackend backend) const {
  return internal_factory_->BackendCodecs(backend);
}

std::vector<webrtc::SdpVideoFormat> VideoEncoderFactory::GetImplementations()
    const {
  return internal_factory_->GetImplementations();
}

VideoEncoderFactory::CodecSupport VideoEncoderFactory::QueryCodecSupport(
    const webrtc::SdpVideoFormat& format,
    std::optional<std::string> scalability_mode) const {
  return internal_factory_->QueryCodecSupport(format, scalability_mode);
}

namespace {

// Real encoders can never consume pre-encoded access units, but frames
// carrying an EncodedVideoFrameBuffer can still reach one in the window
// between stream startup and the sender's encoder selector switching onto
// the pass-through backend. Some platform encoders blind-cast native
// buffers (macOS ObjCVideoEncoder casts to ObjCFrameBuffer and retains a
// garbage pointer), so forwarding such a frame is a crash, not a graceful
// failure. Drop it instead: the selector switches shortly after, and the
// pass-through encoder requests a fresh keyframe when it takes over.
// Also preserve presentation timestamps across raw encoder backends that
// discard them. The pass-through encoder copies them directly from its input.
class VideoEncoderWrapper final : public webrtc::VideoEncoder,
                                  private webrtc::EncodedImageCallback {
 public:
  explicit VideoEncoderWrapper(std::unique_ptr<webrtc::VideoEncoder> encoder,
                               webrtc::SdpVideoFormat format)
      : format_(std::move(format)), encoder_(std::move(encoder)) {
    // Semaphore patch: the tap this encoder was created for.
    auto tag = format_.parameters.find(kEncoderTapParameter);
    if (tag != format_.parameters.end()) {
      tap_id_ = std::strtoull(tag->second.c_str(), nullptr, 10);
    }
  }

  ~VideoEncoderWrapper() override { Release(); }

  void SetFecControllerOverride(
      webrtc::FecControllerOverride* fec_controller_override) override {
    encoder_->SetFecControllerOverride(fec_controller_override);
  }

  int InitEncode(const webrtc::VideoCodec* codec_settings,
                 const Settings& settings) override {
    const int result = encoder_->InitEncode(codec_settings, settings);
    if (codec_settings) {
      // Semaphore patch: the tap takes the largest configured layer only. Its
      // index can be either end: livekit's SDK orders them high to low.
      top_layer_ = LargestStream(*codec_settings);
      tap_generation_ = 0;
      EncoderDiagnostic(Name() + ": InitEncode " +
                        DescribeInit(*codec_settings));
    }
    if (result == WEBRTC_VIDEO_CODEC_OK) {
      const EncoderInfo info = encoder_->GetEncoderInfo();
      EncoderDiagnostic(Name() + ": created " + info.implementation_name +
                        (info.is_hardware_accelerated ? " (hardware)"
                                                      : " (software)"));
      initialized_ = true;
    } else {
      EncoderDiagnostic(Name() + ": InitEncode failed, code " +
                        std::to_string(result));
    }
    frames_in_ = 0;
    frames_out_ = 0;
    keyframes_ = 0;
    dropped_ = 0;
    bytes_out_ = 0;
    last_report_ms_ = webrtc::TimeMillis();
    return result;
  }

  int32_t RegisterEncodeCompleteCallback(
      webrtc::EncodedImageCallback* callback) override {
    callback_ = callback;
    return encoder_->RegisterEncodeCompleteCallback(callback ? this : nullptr);
  }

  int32_t Release() override {
    // Release and unregister the backend before clearing local state.
    // The backend holds only a non-owning pointer to this wrapper.
    const int32_t result = encoder_->Release();
    if (initialized_) {
      EncoderDiagnostic(Name() + ": Release");
      initialized_ = false;
    }
    encoder_->RegisterEncodeCompleteCallback(nullptr);
    callback_ = nullptr;
    webrtc::MutexLock lock(&timestamps_mutex_);
    timestamps_.clear();
    tap_times_.clear();
    return result;
  }

  int32_t Encode(
      const webrtc::VideoFrame& frame,
      const std::vector<webrtc::VideoFrameType>* frame_types) override {
    if (livekit::EncodedVideoFrameBuffer::FromNative(
            frame.video_frame_buffer().get())) {
      static std::atomic<bool> logged{false};
      if (!logged.exchange(true)) {
        RTC_LOG(LS_WARNING)
            << "Dropping pre-encoded access unit sent to a non pass-through "
               "encoder; waiting for the sender to switch onto the "
               "pass-through backend";
      }
      return WEBRTC_VIDEO_CODEC_OK;
    }
    if (auto timestamp = frame.presentation_timestamp()) {
      webrtc::MutexLock lock(&timestamps_mutex_);
      // Retain keys for all simulcast layers, bounded even when frames drop.
      timestamps_.emplace_back(frame.rtp_timestamp(), *timestamp);
      if (timestamps_.size() > kMaxTimestampEntries) {
        timestamps_.pop_front();
      }
    }
    ++frames_in_;
    if (frame_types && !frame_types->empty() &&
        (*frame_types)[0] == webrtc::VideoFrameType::kVideoFrameKey) {
      EncoderDiagnostic(Name() + ": keyframe requested");
    }
    // Semaphore patch: remember the capture time for the tap, and ask the top
    // layer for a keyframe when a sink starts and every 4 s after.
    std::vector<webrtc::VideoFrameType> tapped_types;
    if (tap_id_ != 0) {
      const uint64_t generation = encoder_tap_generation(tap_id_);
      if (generation != 0) {
        const int64_t now_us = frame.timestamp_us();
        {
          webrtc::MutexLock lock(&timestamps_mutex_);
          tap_times_.emplace_back(frame.rtp_timestamp(), now_us);
          if (tap_times_.size() > kMaxTimestampEntries) {
            tap_times_.pop_front();
          }
        }
        const bool fresh =
            generation != tap_generation_ ||
            now_us - last_tap_keyframe_us_ >= kTapKeyframeIntervalUs;
        const bool wanted = encoder_tap_wants_keyframe(tap_id_);
        if (!wanted) {
          tap_retry_us_ = kTapKeyframeRetryUs;
        }
        if (fresh ||
            (wanted && now_us - last_tap_keyframe_us_ >= tap_retry_us_)) {
          tap_retry_us_ =
              fresh ? kTapKeyframeRetryUs
                    : std::min(tap_retry_us_ * 2, kTapKeyframeIntervalUs);
          tap_generation_ = generation;
          last_tap_keyframe_us_ = now_us;
          if (frame_types) {
            tapped_types = *frame_types;
          }
          if (tapped_types.size() <= static_cast<size_t>(top_layer_)) {
            tapped_types.resize(top_layer_ + 1,
                                webrtc::VideoFrameType::kVideoFrameDelta);
          }
          tapped_types[top_layer_] = webrtc::VideoFrameType::kVideoFrameKey;
          frame_types = &tapped_types;
        }
      }
    }
    const int32_t result = encoder_->Encode(frame, frame_types);
    if (result != WEBRTC_VIDEO_CODEC_OK) {
      EncoderDiagnostic(Name() + ": Encode failed, code " +
                        std::to_string(result));
    }
    MaybeReport();
    return result;
  }

  void SetRates(const RateControlParameters& parameters) override {
    target_bps_ = parameters.bitrate.get_sum_bps();
    encoder_->SetRates(parameters);
  }

  void OnPacketLossRateUpdate(float packet_loss_rate) override {
    encoder_->OnPacketLossRateUpdate(packet_loss_rate);
  }

  void OnRttUpdate(int64_t rtt_ms) override { encoder_->OnRttUpdate(rtt_ms); }

  void OnLossNotification(const LossNotification& loss_notification) override {
    encoder_->OnLossNotification(loss_notification);
  }

  EncoderInfo GetEncoderInfo() const override {
    return encoder_->GetEncoderInfo();
  }

 private:
  Result OnEncodedImage(
      const webrtc::EncodedImage& image,
      const webrtc::CodecSpecificInfo* codec_specific_info) override {
    // EncodedImage copies share the encoded buffer; no payload is copied.
    webrtc::EncodedImage output = image;
    {
      webrtc::MutexLock lock(&timestamps_mutex_);
      auto it = std::find_if(timestamps_.rbegin(), timestamps_.rend(),
                             [&image](const auto& entry) {
                               return entry.first == image.RtpTimestamp();
                             });
      if (it != timestamps_.rend()) {
        output.SetPresentationTimestamp(it->second);
      }
    }
    ++frames_out_;
    bytes_out_ += image.size();
    if (image._frameType == webrtc::VideoFrameType::kVideoFrameKey) {
      ++keyframes_;
      std::string line = Name() + ": keyframe " +
                         std::to_string(image._encodedWidth) + "x" +
                         std::to_string(image._encodedHeight);
      if (EqualsIgnoreAsciiCase(format_.name, "H264")) {
        line += std::string(" SPS ") +
                (HasAnnexBNal(image.data(), image.size(), 7) ? "yes" : "no") +
                " PPS " +
                (HasAnnexBNal(image.data(), image.size(), 8) ? "yes" : "no");
      }
      EncoderDiagnostic(line);
    }
    TapImage(image);
    return callback_->OnEncodedImage(output, codec_specific_info);
  }

  void OnFrameDropped(uint32_t rtp_timestamp, int spatial_id,
                      bool is_end_of_temporal_unit) override {
    ++dropped_;
    callback_->OnFrameDropped(rtp_timestamp, spatial_id,
                              is_end_of_temporal_unit);
  }

  // Semaphore patch: the simulcast index of the layer with the most pixels.
  static int LargestStream(const webrtc::VideoCodec& codec) {
    int largest = 0;
    for (int i = 1; i < codec.numberOfSimulcastStreams; ++i) {
      const auto& stream = codec.simulcastStream[i];
      const auto& best = codec.simulcastStream[largest];
      if (static_cast<int>(stream.width) * stream.height >
          static_cast<int>(best.width) * best.height) {
        largest = i;
      }
    }
    return largest;
  }

  // Semaphore patch: copies the top layer's frame to the tap. It never blocks
  // or fails the send (src/encoder_tap.rs).
  void TapImage(const webrtc::EncodedImage& image) {
    if (tap_id_ == 0 || image.SimulcastIndex().value_or(0) != top_layer_ ||
        encoder_tap_generation(tap_id_) == 0) {
      return;
    }
    std::optional<int64_t> capture_time_us;
    {
      webrtc::MutexLock lock(&timestamps_mutex_);
      auto it = std::find_if(tap_times_.rbegin(), tap_times_.rend(),
                             [&image](const auto& entry) {
                               return entry.first == image.RtpTimestamp();
                             });
      if (it != tap_times_.rend()) {
        capture_time_us = it->second;
      }
    }
    // Encoded before the sink attached.
    if (!capture_time_us) {
      return;
    }
    encoder_tap_deliver(
        tap_id_, rust::Slice<const uint8_t>(image.data(), image.size()),
        *capture_time_us,
        image._frameType == webrtc::VideoFrameType::kVideoFrameKey,
        image._encodedWidth, image._encodedHeight,
        rust::Str(format_.name.data(), format_.name.size()));
  }

  std::string Name() const { return "encoder " + format_.name; }

  static std::string LayerText(int width,
                               int height,
                               float fps,
                               int kbps) {
    return std::to_string(width) + "x" + std::to_string(height) + "@" +
           std::to_string(static_cast<int>(fps + 0.5f)) + " " +
           std::to_string(kbps) + "kbps";
  }

  std::string DescribeInit(const webrtc::VideoCodec& codec) const {
    std::string line;
    auto profile = format_.parameters.find("profile-level-id");
    if (profile != format_.parameters.end()) {
      line += "profile " + profile->second + " ";
    }
    const int layers =
        std::max(1, static_cast<int>(codec.numberOfSimulcastStreams));
    line += std::to_string(layers) + (layers == 1 ? " layer " : " layers ");
    if (codec.numberOfSimulcastStreams == 0) {
      line += LayerText(codec.width, codec.height, codec.maxFramerate,
                        codec.startBitrate);
    } else {
      for (int i = 0; i < codec.numberOfSimulcastStreams; ++i) {
        const auto& stream = codec.simulcastStream[i];
        if (i > 0) {
          line += "; ";
        }
        line += LayerText(stream.width, stream.height, stream.maxFramerate,
                          stream.maxBitrate);
      }
    }
    return line;
  }

  static bool HasAnnexBNal(const uint8_t* data, size_t size, uint8_t type) {
    for (size_t i = 0; i + 3 < size; ++i) {
      if (data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 &&
          (data[i + 3] & 0x1f) == type) {
        return true;
      }
    }
    return false;
  }

  /// One line every 10 s: frames in and out, keyframes, target and actual
  /// bitrate. Bounded because it only runs when a frame is encoded.
  void MaybeReport() {
    constexpr int64_t kIntervalMs = 10000;
    const int64_t now = webrtc::TimeMillis();
    if (now - last_report_ms_ < kIntervalMs) {
      return;
    }
    const double seconds = static_cast<double>(now - last_report_ms_) / 1000.0;
    const double actual_kbps =
        seconds > 0 ? bytes_out_ * 8.0 / 1000.0 / seconds : 0;
    EncoderDiagnostic(
        Name() + ": 10s frames in=" + std::to_string(frames_in_) +
        " out=" + std::to_string(frames_out_) +
        " keyframes=" + std::to_string(keyframes_) +
        " dropped=" + std::to_string(dropped_) +
        " target_bps=" + std::to_string(target_bps_) +
        " actual_kbps=" +
        std::to_string(static_cast<int>(actual_kbps + 0.5)));
    frames_in_ = 0;
    frames_out_ = 0;
    keyframes_ = 0;
    dropped_ = 0;
    bytes_out_ = 0;
    last_report_ms_ = now;
  }

  webrtc::SdpVideoFormat format_;
  // Non-owning downstream callback registered by WebRTC.
  webrtc::EncodedImageCallback* callback_ = nullptr;
  webrtc::Mutex timestamps_mutex_;
  std::deque<std::pair<uint32_t, webrtc::Timestamp>> timestamps_;
  // Semaphore patch: the tap. `top_layer_` is set in InitEncode, the rest
  // used on the encoding thread; `tap_times_` is guarded like `timestamps_`.
  uint64_t tap_id_ = 0;
  int top_layer_ = 0;
  uint64_t tap_generation_ = 0;
  int64_t last_tap_keyframe_us_ = 0;
  int64_t tap_retry_us_ = kTapKeyframeRetryUs;
  std::deque<std::pair<uint32_t, int64_t>> tap_times_;
  static constexpr size_t kMaxTimestampEntries = 300;
  // Semaphore patch: what the 10 s diagnostic line reports.
  bool initialized_ = false;
  uint64_t frames_in_ = 0;
  uint64_t frames_out_ = 0;
  uint64_t keyframes_ = 0;
  uint64_t dropped_ = 0;
  uint64_t bytes_out_ = 0;
  uint64_t target_bps_ = 0;
  int64_t last_report_ms_ = 0;
  // Destroy the backend before the state its callbacks can access.
  std::unique_ptr<webrtc::VideoEncoder> encoder_;
};

}  // namespace

std::unique_ptr<webrtc::VideoEncoder> VideoEncoderFactory::Create(
    const webrtc::Environment& env,
    const webrtc::SdpVideoFormat& format) {
  std::unique_ptr<webrtc::VideoEncoder> encoder;
  if (format.IsCodecInList(internal_factory_->GetSupportedFormats())) {
    // Semaphore patch: a software fallback per layer when hardware encodes it.
    webrtc::VideoEncoderFactory* fallback =
        internal_factory_->UsesHardwareEncoder(format)
            ? software_fallback_factory_.get()
            : nullptr;
    if (fallback && fallback->GetSupportedFormats().empty()) {
      fallback = nullptr;
    }
    encoder = std::make_unique<webrtc::SimulcastEncoderAdapter>(
        env, internal_factory_.get(), fallback, format);
  }

  if (encoder && BackendFromFormat(format) != VideoEncoderBackend::PreEncoded) {
    encoder =
        std::make_unique<VideoEncoderWrapper>(std::move(encoder), format);
  }

  return encoder;
}

// Semaphore patch: see the header.
int64_t webrtc_time_micros() {
  return webrtc::TimeMicros();
}

}  // namespace livekit_ffi
