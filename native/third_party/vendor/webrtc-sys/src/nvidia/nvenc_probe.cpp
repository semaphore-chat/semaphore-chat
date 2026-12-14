// Semaphore patch: NVENC's probe, split out of the encoder factory (see nvenc_probe.h).
//
// Building an encoder factory is not encoding, and it must not touch the GPU: cuInit and
// cuCtxCreate wake the GPU and hold VRAM for the rest of the process (#1106). So the factory
// answers from files alone (NvencLikely) until ProbeNvenc has run, which the app calls when a
// screen share starts. This probe initialises CUDA for a moment, opens an encode session to see
// that the GPU really can encode H.264, and releases both before returning.

#include "nvenc_probe.h"

#include <dlfcn.h>
#include <unistd.h>

#include <algorithm>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <vector>

#include <cuda.h>
#include "nvEncodeAPI.h"
#include "rtc_base/logging.h"

namespace livekit_ffi {
namespace {

constexpr char kProcDriverVersion[] = "/proc/driver/nvidia/version";
constexpr char kCudaLibrary[] = "libcuda.so.1";
constexpr char kNvencLibrary[] = "libnvidia-encode.so.1";
constexpr char kNvdecLibrary[] = "libnvcuvid.so.1";

std::mutex& probe_mutex() {
  static std::mutex mutex;
  return mutex;
}

NvencProbeResult g_probe;
bool g_likely_computed = false;
bool g_likely = false;
std::string g_likely_reason;

bool FileReadable(const std::string& path) {
  return access(path.c_str(), R_OK) == 0;
}

std::vector<std::string> SplitPath(const char* value) {
  std::vector<std::string> parts;
  std::string current;
  for (const char* c = value; *c; ++c) {
    if (*c == ':') {
      if (!current.empty()) {
        parts.push_back(current);
      }
      current.clear();
    } else {
      current += *c;
    }
  }
  if (!current.empty()) {
    parts.push_back(current);
  }
  return parts;
}

// Where the loader looks, without asking it: the NVIDIA driver installs its libraries in the
// distribution's multiarch folder (Debian, Ubuntu) or /usr/lib64 (Fedora) or /usr/lib (Arch),
// and the container runtime mounts them there too. LD_LIBRARY_PATH comes first. Checking files
// loads nothing; dlopen would map the driver into every process that never shares its screen.
std::vector<std::string> DefaultLibraryDirs() {
  std::vector<std::string> dirs;
  const char* env = getenv("LD_LIBRARY_PATH");
  if (env && *env) {
    dirs = SplitPath(env);
  }
  for (const char* dir : {"/usr/lib/x86_64-linux-gnu", "/lib/x86_64-linux-gnu",
                          "/usr/lib64", "/lib64", "/usr/lib", "/lib",
                          "/usr/local/lib"}) {
    dirs.emplace_back(dir);
  }
  return dirs;
}

// The library's path in the first folder that has it, or "".
std::string LibraryIn(const std::string& name,
                      const std::vector<std::string>& dirs) {
  for (const std::string& dir : dirs) {
    const std::string path = dir + "/" + name;
    if (FileReadable(path)) {
      return path;
    }
  }
  return std::string();
}

bool LibraryLoads(const char* name) {
  void* handle = dlopen(name, RTLD_LAZY | RTLD_LOCAL);
  if (!handle) {
    return false;
  }
  dlclose(handle);
  return true;
}

bool GuidEquals(const GUID& lhs, const GUID& rhs) {
  return std::memcmp(&lhs, &rhs, sizeof(GUID)) == 0;
}

bool SupportsEncodeGuid(NV_ENCODE_API_FUNCTION_LIST& fnList,
                        void* hEncoder,
                        const GUID& encodeGuid) {
  uint32_t guid_count = 0;
  if (fnList.nvEncGetEncodeGUIDCount(hEncoder, &guid_count) != NV_ENC_SUCCESS ||
      guid_count == 0) {
    return false;
  }
  std::vector<GUID> guids(guid_count);
  uint32_t written = 0;
  if (fnList.nvEncGetEncodeGUIDs(hEncoder, guids.data(), guid_count, &written) !=
          NV_ENC_SUCCESS ||
      written == 0) {
    return false;
  }
  written = std::min(written, guid_count);
  return std::any_of(guids.begin(), guids.begin() + written,
                     [&](const GUID& guid) { return GuidEquals(guid, encodeGuid); });
}

bool SupportsInputFormat(NV_ENCODE_API_FUNCTION_LIST& fnList,
                         void* hEncoder,
                         const GUID& encodeGuid,
                         NV_ENC_BUFFER_FORMAT required) {
  uint32_t count = 0;
  if (fnList.nvEncGetInputFormatCount(hEncoder, encodeGuid, &count) !=
          NV_ENC_SUCCESS ||
      count == 0) {
    return false;
  }
  std::vector<NV_ENC_BUFFER_FORMAT> formats(count);
  uint32_t written = 0;
  if (fnList.nvEncGetInputFormats(hEncoder, encodeGuid, formats.data(), count,
                                  &written) != NV_ENC_SUCCESS ||
      written == 0) {
    return false;
  }
  written = std::min(written, count);
  return std::any_of(formats.begin(), formats.begin() + written,
                     [&](NV_ENC_BUFFER_FORMAT format) {
                       return format == required;
                     });
}

// The largest frame the encoder takes (NV_ENC_CAPS_WIDTH_MAX and HEIGHT_MAX), when it answers.
bool DimensionCaps(NV_ENCODE_API_FUNCTION_LIST& fnList,
                   void* hEncoder,
                   const GUID& encodeGuid,
                   uint32_t* max_width,
                   uint32_t* max_height) {
  NV_ENC_CAPS_PARAM caps = {NV_ENC_CAPS_PARAM_VER};
  int width = 0;
  caps.capsToQuery = NV_ENC_CAPS_WIDTH_MAX;
  if (fnList.nvEncGetEncodeCaps(hEncoder, encodeGuid, &caps, &width) !=
          NV_ENC_SUCCESS ||
      width <= 0) {
    return false;
  }
  int height = 0;
  caps.capsToQuery = NV_ENC_CAPS_HEIGHT_MAX;
  if (fnList.nvEncGetEncodeCaps(hEncoder, encodeGuid, &caps, &height) !=
          NV_ENC_SUCCESS ||
      height <= 0) {
    return false;
  }
  *max_width = static_cast<uint32_t>(width);
  *max_height = static_cast<uint32_t>(height);
  return true;
}

// What the app's encoder needs: an H.264 encoder that takes NV12 (NV_ENC_BUFFER_FORMAT_IYUV),
// which is what NvidiaH264EncoderImpl feeds it, and can encode at a positive size. The
// Constrained Baseline profile is set on the encoder itself
// (NV_ENC_H264_PROFILE_BASELINE_GUID); NVENC has no profile capability query. The caps come
// back with it: the app caps a screen share's top layer to them.
bool SupportsAppH264Encoder(NV_ENCODE_API_FUNCTION_LIST& fnList,
                            void* hEncoder,
                            uint32_t* max_width,
                            uint32_t* max_height) {
  return SupportsEncodeGuid(fnList, hEncoder, NV_ENC_CODEC_H264_GUID) &&
         SupportsInputFormat(fnList, hEncoder, NV_ENC_CODEC_H264_GUID,
                             NV_ENC_BUFFER_FORMAT_IYUV) &&
         DimensionCaps(fnList, hEncoder, NV_ENC_CODEC_H264_GUID, max_width,
                       max_height);
}

bool SupportsAv1Encoder(NV_ENCODE_API_FUNCTION_LIST& fnList, void* hEncoder) {
  uint32_t max_width = 0;
  uint32_t max_height = 0;
  return SupportsEncodeGuid(fnList, hEncoder, NV_ENC_CODEC_AV1_GUID) &&
         SupportsInputFormat(fnList, hEncoder, NV_ENC_CODEC_AV1_GUID,
                             NV_ENC_BUFFER_FORMAT_IYUV) &&
         DimensionCaps(fnList, hEncoder, NV_ENC_CODEC_AV1_GUID, &max_width,
                       &max_height);
}

NvencProbeResult Probe() {
  NvencProbeResult result;
  result.state = NvencState::kUnavailable;

  if (!FileReadable(kProcDriverVersion)) {
    result.report = std::string("no ") + kProcDriverVersion;
    return result;
  }
  if (!LibraryLoads(kCudaLibrary)) {
    result.report = std::string(kCudaLibrary) + " is not installed";
    return result;
  }
  if (!LibraryLoads(kNvencLibrary)) {
    result.report = std::string(kNvencLibrary) + " is not installed";
    return result;
  }

  void* module = dlopen(kNvencLibrary, RTLD_LAZY | RTLD_LOCAL);
  if (!module) {
    result.report = std::string("cannot load ") + kNvencLibrary;
    return result;
  }
  auto GetMaxSupportedVersion =
      (NVENCSTATUS(NVENCAPI*)(uint32_t*))dlsym(
          module, "NvEncodeAPIGetMaxSupportedVersion");
  auto CreateInstance =
      (NVENCSTATUS(NVENCAPI*)(NV_ENCODE_API_FUNCTION_LIST*))dlsym(
          module, "NvEncodeAPICreateInstance");
  if (!GetMaxSupportedVersion || !CreateInstance) {
    result.report = "NVENC API entry points are not in " +
                    std::string(kNvencLibrary);
    dlclose(module);
    return result;
  }

  NV_ENCODE_API_FUNCTION_LIST fnList = {NV_ENCODE_API_FUNCTION_LIST_VER};
  CUcontext cu_ctx = nullptr;
  void* h_encoder = nullptr;
  char device_name[80] = {};

  do {
    uint32_t max_version = 0;
    if (GetMaxSupportedVersion(&max_version) != NV_ENC_SUCCESS) {
      result.report = "NvEncodeAPIGetMaxSupportedVersion failed";
      break;
    }
    const uint32_t current =
        (NVENCAPI_MAJOR_VERSION << 4) | NVENCAPI_MINOR_VERSION;
    if (current > max_version) {
      result.report = "the NVIDIA driver is too old for the NVENC SDK: driver " +
                      std::to_string(max_version) + ", SDK " +
                      std::to_string(current);
      break;
    }
    if (CreateInstance(&fnList) != NV_ENC_SUCCESS) {
      result.report = "NvEncodeAPICreateInstance failed";
      break;
    }
    if (cuInit(0) != CUDA_SUCCESS) {
      result.report = "cuInit failed";
      break;
    }
    CUdevice device;
    if (cuDeviceGet(&device, 0) != CUDA_SUCCESS) {
      result.report = "cuDeviceGet failed";
      break;
    }
    cuDeviceGetName(device_name, sizeof(device_name), device);
    result.device = device_name;
#if CUDA_VERSION >= 13000
    if (cuCtxCreate(&cu_ctx, nullptr, 0, device) != CUDA_SUCCESS) {
#else
    if (cuCtxCreate(&cu_ctx, 0, device) != CUDA_SUCCESS) {
#endif
      result.report = std::string("cuCtxCreate failed on \"") + device_name +
                      "\"";
      cu_ctx = nullptr;
      break;
    }

    NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS session = {
        NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER};
    session.device = cu_ctx;
    session.deviceType = NV_ENC_DEVICE_TYPE_CUDA;
    session.apiVersion = NVENCAPI_VERSION;
    const NVENCSTATUS status = fnList.nvEncOpenEncodeSessionEx(&session, &h_encoder);
    if (status != NV_ENC_SUCCESS || !h_encoder) {
      result.report = std::string("\"") + device_name +
                      "\" has no NVENC encoder (status " +
                      std::to_string(status) + ")";
      break;
    }
    if (!SupportsAppH264Encoder(fnList, h_encoder, &result.max_width,
                               &result.max_height)) {
      result.report = std::string("\"") + device_name +
                      "\" cannot encode H.264 at a positive size from NV12";
      break;
    }

    result.av1_supported = SupportsAv1Encoder(fnList, h_encoder);
    result.state = NvencState::kAvailable;
  } while (false);

  if (h_encoder) {
    fnList.nvEncDestroyEncoder(h_encoder);
  }
  if (cu_ctx) {
    const CUresult destroyed = cuCtxDestroy(cu_ctx);
    if (destroyed != CUDA_SUCCESS) {
      RTC_LOG(LS_ERROR) << "NVENC probe: cuCtxDestroy failed: "
                        << static_cast<int>(destroyed);
    }
  }
  dlclose(module);
  return result;
}

bool LikelyIn(const std::string& proc_version,
              const std::vector<std::string>& library_dirs,
              const std::vector<std::string>& libraries,
              std::string* reason) {
  std::string found;
  if (!FileReadable(proc_version)) {
    if (reason) {
      *reason = "no " + proc_version;
    }
    return false;
  }
  found += proc_version + "\n";
  for (const std::string& library : libraries) {
    const std::string path = LibraryIn(library, library_dirs);
    if (path.empty()) {
      found += library + " is not on the loader path\n";
      if (reason) {
        *reason = found;
      }
      return false;
    }
    found += path + "\n";
  }
  if (reason) {
    *reason = found;
  }
  return true;
}

}  // namespace

NvencProbeResult ProbeNvenc() {
  std::lock_guard<std::mutex> lock(probe_mutex());
  if (g_probe.state == NvencState::kNotProbed) {
    g_probe = Probe();
    RTC_LOG(LS_INFO) << "NVENC probe: "
                     << (g_probe.state == NvencState::kAvailable
                             ? "H.264 on \"" + g_probe.device + "\""
                             : std::string("unavailable"))
                     << "\n"
                     << g_probe.report;
  }
  return g_probe;
}

NvencProbeResult NvencProbeState() {
  std::lock_guard<std::mutex> lock(probe_mutex());
  return g_probe;
}

bool NvencLikely(std::string* reason) {
  std::lock_guard<std::mutex> lock(probe_mutex());
  if (!g_likely_computed) {
    g_likely = LikelyIn(kProcDriverVersion, DefaultLibraryDirs(),
                        {kCudaLibrary, kNvencLibrary}, &g_likely_reason);
    g_likely_computed = true;
  }
  if (reason) {
    *reason = g_likely_reason;
  }
  return g_likely;
}

bool NvencLikelyIn(const std::string& proc_version,
                   const std::vector<std::string>& library_dirs,
                   std::string* reason) {
  return LikelyIn(proc_version, library_dirs, {kCudaLibrary, kNvencLibrary},
                  reason);
}

bool NvdecLikely() {
  return LikelyIn(kProcDriverVersion, DefaultLibraryDirs(),
                  {kCudaLibrary, kNvdecLibrary}, nullptr);
}

}  // namespace livekit_ffi
