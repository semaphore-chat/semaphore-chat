// Semaphore patch: see mediafoundation_common.h.

#include "mediafoundation_common.h"

#include <algorithm>
#include <atomic>
#include <cstdio>
#include <cstring>
#include <cwchar>
#include <initializer_list>
#include <iterator>
#include <mutex>
#include <utility>
#include <vector>

#include <d3d10.h>
#include <dxgi.h>

#include "livekit/diagnostics.h"
#include "livekit/h264_level.h"
#include "rtc_base/logging.h"

namespace livekit_ffi {
namespace mediafoundation {

std::string HresultText(HRESULT hr) {
  char buffer[24];
  std::snprintf(buffer, sizeof(buffer), "0x%08lx",
                static_cast<unsigned long>(hr));
  return buffer;
}

namespace {

/// Initializes COM for the calling thread when it isn't yet. A thread already
/// in another apartment (RPC_E_CHANGED_MODE) keeps it: Media Foundation calls
/// still work there, and we must not uninitialize someone else's apartment.
class ScopedCom {
 public:
  ScopedCom() : result_(CoInitializeEx(nullptr, COINIT_MULTITHREADED)) {}
  ~ScopedCom() {
    if (SUCCEEDED(result_)) {
      CoUninitialize();
    }
  }
  ScopedCom(const ScopedCom&) = delete;
  ScopedCom& operator=(const ScopedCom&) = delete;

  bool ok() const {
    return SUCCEEDED(result_) || result_ == RPC_E_CHANGED_MODE;
  }
  HRESULT result() const { return result_; }

 private:
  HRESULT result_;
};

struct MfShutdown {
  ~MfShutdown() { MFShutdown(); }
};

std::string Narrow(const wchar_t* wide) {
  if (wide == nullptr) {
    return {};
  }
  const int length = static_cast<int>(wcslen(wide));
  if (length <= 0) {
    return {};
  }
  const int size = WideCharToMultiByte(CP_UTF8, 0, wide, length, nullptr, 0,
                                       nullptr, nullptr);
  if (size <= 0) {
    return {};
  }
  std::string narrow(static_cast<size_t>(size), '\0');
  WideCharToMultiByte(CP_UTF8, 0, wide, length, narrow.data(), size, nullptr,
                      nullptr);
  return narrow;
}

std::string FriendlyName(IMFActivate* activate) {
  wchar_t* name = nullptr;
  UINT32 length = 0;
  std::string friendly;
  if (SUCCEEDED(activate->GetAllocatedString(MFT_FRIENDLY_NAME_Attribute, &name,
                                             &length))) {
    friendly = Narrow(name);
    CoTaskMemFree(name);
  }
  if (friendly.empty()) {
    friendly = "H.264 encoder MFT";
  }
  return friendly;
}

bool IsHardwareActivate(IMFActivate* activate) {
  MF_ATTRIBUTE_TYPE type;
  if (SUCCEEDED(
          activate->GetItemType(MFT_ENUM_HARDWARE_URL_Attribute, &type))) {
    return true;
  }
  if (SUCCEEDED(activate->GetItemType(MFT_ENUM_HARDWARE_VENDOR_ID_Attribute,
                                      &type))) {
    return true;
  }
  return false;
}

bool IsMicrosoftSoftwareEncoder(IMFActivate* activate) {
  GUID clsid = {};
  if (FAILED(activate->GetGUID(MFT_TRANSFORM_CLSID_Attribute, &clsid))) {
    return false;
  }
  return IsEqualGUID(clsid, CLSID_CMSH264EncoderMFT) != FALSE;
}

/// MFT_ENUM_ADAPTER_LUID (mfapi.h when the SDK targets Windows 10 1703+): a
/// LUID as a blob, the adapter an activation object encodes on. Defined here
/// rather than through the SDK's GUID so the build does not depend on the
/// NTDDI_VERSION the headers were compiled with.
const GUID kAdapterLuidAttribute = {
    0x1d39518c, 0xe220, 0x4da8, {0xa0, 0x7f, 0xba, 0x17, 0x25, 0x52, 0xd6, 0xb1}};

/// MFTEnum2 (mfplat.dll, Windows 10 1703+). Resolved at run time: an older
/// Windows has MFTEnumEx only, and the encoder still works there, without
/// per-adapter enumeration.
using MftEnum2Fn = HRESULT(WINAPI*)(GUID,
                                    UINT32,
                                    const MFT_REGISTER_TYPE_INFO*,
                                    const MFT_REGISTER_TYPE_INFO*,
                                    IMFAttributes*,
                                    IMFActivate***,
                                    UINT32*);

MftEnum2Fn MftEnum2Function() {
  static const MftEnum2Fn function = []() -> MftEnum2Fn {
    HMODULE mfplat = GetModuleHandleW(L"mfplat.dll");
    if (mfplat == nullptr) {
      mfplat = LoadLibraryW(L"mfplat.dll");
    }
    return mfplat == nullptr
               ? nullptr
               : reinterpret_cast<MftEnum2Fn>(
                     GetProcAddress(mfplat, "MFTEnum2"));
  }();
  return function;
}

std::string LuidText(const LUID& luid) {
  char buffer[40];
  std::snprintf(buffer, sizeof(buffer), "0x%08lx:0x%08lx",
                static_cast<unsigned long>(luid.LowPart),
                static_cast<unsigned long>(luid.HighPart));
  return buffer;
}

bool SameLuid(const LUID& a, const LUID& b) {
  return a.LowPart == b.LowPart && a.HighPart == b.HighPart;
}

struct DxgiAdapter {
  LUID luid = {};
  std::string description;
  uint32_t vendor_id = 0;
};

/// Microsoft's software renderer (WARP) is not an encoder adapter.
bool IsSoftwareAdapter(const DXGI_ADAPTER_DESC1& desc) {
  constexpr UINT kMicrosoftVendor = 0x1414;
  constexpr UINT kWarpDevice = 0x8c;
  return (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE) != 0 ||
         (desc.VendorId == kMicrosoftVendor && desc.DeviceId == kWarpDevice);
}

/// The adapters DXGI lists, in its order: the first is normally the one the
/// desktop runs on. No device is created.
std::vector<DxgiAdapter> DxgiAdapters() {
  std::vector<DxgiAdapter> adapters;
  Microsoft::WRL::ComPtr<IDXGIFactory1> factory;
  if (FAILED(CreateDXGIFactory1(IID_PPV_ARGS(factory.GetAddressOf()))) ||
      !factory) {
    return adapters;
  }
  for (UINT index = 0;; ++index) {
    Microsoft::WRL::ComPtr<IDXGIAdapter1> adapter;
    if (factory->EnumAdapters1(index, adapter.GetAddressOf()) != S_OK ||
        !adapter) {
      break;
    }
    DXGI_ADAPTER_DESC1 desc = {};
    if (FAILED(adapter->GetDesc1(&desc)) || IsSoftwareAdapter(desc)) {
      continue;
    }
    DxgiAdapter found;
    found.luid = desc.AdapterLuid;
    found.description = Narrow(desc.Description);
    found.vendor_id = desc.VendorId;
    adapters.push_back(std::move(found));
  }
  return adapters;
}

/// The adapter LUID MFTEnum2 leaves on an activation object, when it has one.
bool ReadAdapterLuid(IMFActivate* activate, LUID* luid) {
  UINT8 blob[sizeof(LUID)] = {};
  UINT32 size = 0;
  if (FAILED(activate->GetBlob(kAdapterLuidAttribute, blob, sizeof(blob),
                               &size)) ||
      size != sizeof(LUID)) {
    return false;
  }
  std::memcpy(luid, blob, sizeof(LUID));
  return true;
}

/// A CLSID as "{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}", empty if unknown.
std::string ClsidText(IMFActivate* activate) {
  GUID clsid = {};
  if (SUCCEEDED(activate->GetGUID(MFT_TRANSFORM_CLSID_Attribute, &clsid))) {
    wchar_t text[64] = {};
    if (StringFromGUID2(clsid, text, static_cast<int>(std::size(text))) > 0) {
      return Narrow(text);
    }
  }
  return std::string();
}

/// The identity used to drop an MFT enumerated twice: per adapter, then in the
/// fallback pass. Its CLSID when the activation object has one.
std::string ActivateKey(IMFActivate* activate) {
  const std::string clsid = ClsidText(activate);
  return clsid.empty() ? FriendlyName(activate) : clsid;
}

/// Collects the hardware H.264 encoder MFTs in the order they are tried. With
/// MFTEnum2 each DXGI adapter is asked for its own MFTs: that is what pairs an
/// MFT (say Intel Quick Sync) with the adapter it runs on, which the D3D11
/// device must match. MFTEnumEx has no adapter parameter, so its MFTs can only
/// be tied to one when the machine has a single adapter.
void CollectHardware(const MFT_REGISTER_TYPE_INFO& input,
                     const MFT_REGISTER_TYPE_INFO& output,
                     bool* failed,
                     std::vector<EncoderChoice>* choices) {
  std::vector<std::string> seen;
  const auto add = [&](const Microsoft::WRL::ComPtr<IMFActivate>& activate,
                       const DxgiAdapter* adapter,
                       const LUID* luid) {
    if (!activate || !IsHardwareActivate(activate.Get())) {
      return;
    }
    std::string key = ActivateKey(activate.Get());
    if (std::find(seen.begin(), seen.end(), key) != seen.end()) {
      return;
    }
    seen.push_back(std::move(key));
    EncoderChoice choice;
    choice.hardware = true;
    choice.name = FriendlyName(activate.Get());
    choice.clsid = ClsidText(activate.Get());
    choice.activate = activate;
    if (adapter != nullptr) {
      choice.vendor_id = adapter->vendor_id;
    }
    if (luid != nullptr) {
      choice.has_adapter_luid = true;
      choice.adapter_luid = *luid;
      choice.luid = LuidText(*luid);
    }
    if (adapter != nullptr) {
      choice.adapter = adapter->description;
    }
    choices->push_back(std::move(choice));
  };

  const UINT32 flags = MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SYNCMFT |
                       MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER;
  const std::vector<DxgiAdapter> adapters = DxgiAdapters();
  const MftEnum2Fn mft_enum2 = MftEnum2Function();

  if (mft_enum2 != nullptr) {
    for (const DxgiAdapter& adapter : adapters) {
      Microsoft::WRL::ComPtr<IMFAttributes> attributes;
      if (FAILED(MFCreateAttributes(attributes.GetAddressOf(), 1)) ||
          !attributes) {
        continue;
      }
      if (FAILED(attributes->SetBlob(
              kAdapterLuidAttribute,
              reinterpret_cast<const UINT8*>(&adapter.luid), sizeof(LUID)))) {
        continue;
      }
      IMFActivate** activates = nullptr;
      UINT32 count = 0;
      const HRESULT hr =
          mft_enum2(MFT_CATEGORY_VIDEO_ENCODER, flags, &input, &output,
                    attributes.Get(), &activates, &count);
      if (FAILED(hr)) {
        if (failed != nullptr) {
          *failed = true;
        }
        RTC_LOG(LS_WARNING) << "Media Foundation: MFTEnum2 for adapter "
                            << adapter.description
                            << " failed: " << HresultText(hr);
        continue;
      }
      for (UINT32 i = 0; i < count; ++i) {
        Microsoft::WRL::ComPtr<IMFActivate> activate;
        activate.Attach(activates[i]);
        add(activate, &adapter, &adapter.luid);
      }
      if (activates != nullptr) {
        CoTaskMemFree(activates);
      }
    }
  }

  if (!choices->empty()) {
    return;
  }

  // No per-adapter results: an older Windows without MFTEnum2, DXGI naming no
  // adapter, or a hardware MFT with no adapter of its own. Offer the hardware
  // MFTs anyway, with whatever adapter association can be had.
  IMFActivate** activates = nullptr;
  UINT32 count = 0;
  HRESULT hr = E_FAIL;
  if (mft_enum2 != nullptr) {
    hr = mft_enum2(MFT_CATEGORY_VIDEO_ENCODER, flags, &input, &output, nullptr,
                   &activates, &count);
  } else {
    hr = MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, flags, &input, &output,
                   &activates, &count);
  }
  if (FAILED(hr)) {
    if (failed != nullptr) {
      *failed = true;
    }
    RTC_LOG(LS_WARNING) << "Media Foundation: hardware MFT enumeration failed: "
                        << HresultText(hr);
    return;
  }
  for (UINT32 i = 0; i < count; ++i) {
    Microsoft::WRL::ComPtr<IMFActivate> activate;
    activate.Attach(activates[i]);
    if (!activate || !IsHardwareActivate(activate.Get())) {
      continue;
    }
    LUID luid = {};
    bool has_luid = ReadAdapterLuid(activate.Get(), &luid);
    const DxgiAdapter* adapter = nullptr;
    if (has_luid) {
      const auto match =
          std::find_if(adapters.begin(), adapters.end(),
                       [&](const DxgiAdapter& candidate) {
                         return SameLuid(candidate.luid, luid);
                       });
      if (match != adapters.end()) {
        adapter = &*match;
      }
    } else if (adapters.size() == 1) {
      // One adapter on the machine: a hardware MFT can only be on it.
      luid = adapters.front().luid;
      adapter = &adapters.front();
      has_luid = true;
    }
    add(activate, adapter, has_luid ? &luid : nullptr);
  }
  if (activates != nullptr) {
    CoTaskMemFree(activates);
  }
}

/// Collects the software H.264 encoder MFTs, Microsoft's own first: the other
/// software MFTs are installed by applications and may be trial versions.
void CollectSoftware(const MFT_REGISTER_TYPE_INFO& input,
                     const MFT_REGISTER_TYPE_INFO& output,
                     bool* failed,
                     std::vector<EncoderChoice>* choices) {
  IMFActivate** activates = nullptr;
  UINT32 count = 0;
  const HRESULT hr =
      MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER,
                MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT, &input, &output,
                &activates, &count);
  if (FAILED(hr)) {
    if (failed != nullptr) {
      *failed = true;
    }
    RTC_LOG(LS_WARNING) << "Media Foundation: software MFTEnumEx failed: "
                        << HresultText(hr);
    return;
  }
  std::vector<Microsoft::WRL::ComPtr<IMFActivate>> found;
  for (UINT32 i = 0; i < count; ++i) {
    Microsoft::WRL::ComPtr<IMFActivate> activate;
    activate.Attach(activates[i]);
    if (activate && !IsHardwareActivate(activate.Get())) {
      found.push_back(std::move(activate));
    }
  }
  if (activates != nullptr) {
    CoTaskMemFree(activates);
  }
  const auto microsoft =
      std::find_if(found.begin(), found.end(),
                   [](const Microsoft::WRL::ComPtr<IMFActivate>& activate) {
                     return IsMicrosoftSoftwareEncoder(activate.Get());
                   });
  if (microsoft != found.end() && microsoft != found.begin()) {
    std::iter_swap(found.begin(), microsoft);
  }
  for (const auto& activate : found) {
    EncoderChoice choice;
    choice.name = FriendlyName(activate.Get());
    choice.clsid = ClsidText(activate.Get());
    choice.activate = activate;
    choices->push_back(std::move(choice));
  }
}

std::mutex g_preferred_mutex;
std::string g_preferred_label;
std::string g_preferred_clsid;
uint32_t g_preferred_vendor_id = 0;
std::string g_preferred_adapter;

bool MatchesPreferred(const EncoderChoice& choice) {
  std::lock_guard<std::mutex> lock(g_preferred_mutex);
  if (g_preferred_clsid.empty() || choice.clsid != g_preferred_clsid) {
    return false;
  }
  // The CLSID is stable across reboots; the LUID is not. The GPU is matched
  // by its PCI vendor id or its description.
  return (g_preferred_vendor_id != 0 &&
          choice.vendor_id == g_preferred_vendor_id) ||
         (!g_preferred_adapter.empty() && choice.adapter == g_preferred_adapter) ||
         (g_preferred_vendor_id == 0 && g_preferred_adapter.empty());
}

std::vector<EncoderChoice> ChoicesImpl(bool* failed) {
  std::vector<EncoderChoice> choices;
  ScopedCom com;
  if (!com.ok() || !EnsureStarted()) {
    if (failed != nullptr) {
      *failed = true;
    }
    RTC_LOG(LS_WARNING) << "Media Foundation: CoInitializeEx/MFStartup failed: "
                        << HresultText(com.result());
    return choices;
  }
  const MFT_REGISTER_TYPE_INFO input = {MFMediaType_Video, MFVideoFormat_NV12};
  const MFT_REGISTER_TYPE_INFO output = {MFMediaType_Video,
                                         MFVideoFormat_H264};
  CollectHardware(input, output, failed, &choices);
  CollectSoftware(input, output, failed, &choices);
  // The Video encoder setting's pick first; anything else keeps the automatic
  // order, so a stale setting is Automatic.
  const auto preferred =
      std::find_if(choices.begin(), choices.end(), MatchesPreferred);
  if (preferred != choices.end()) {
    std::rotate(choices.begin(), preferred, preferred + 1);
  }
  return choices;
}

EnumeratedChoice EnumerateChoice(bool* failed) {
  EnumeratedChoice choice;
  const auto candidates = ChoicesImpl(failed);
  std::string devices;
  for (const auto& candidate : candidates) {
    if (!devices.empty()) {
      devices += "; ";
    }
    if (!candidate.hardware) {
      devices += "software ";
    }
    devices += DescribeChoice(candidate);
  }
  choice.devices = std::move(devices);
  const auto hardware =
      std::find_if(candidates.begin(), candidates.end(),
                   [](const EncoderChoice& candidate) {
                     return candidate.hardware;
                   });
  if (hardware != candidates.end()) {
    choice.available = true;
    choice.hardware = true;
    choice.name = hardware->name;
  } else if (!candidates.empty()) {
    choice.available = true;
    choice.name = candidates.front().name;
  }
  return choice;
}

/// The enumeration, run once. A failure to look (COM, MFStartup, MFTEnumEx) is
/// not evidence that no MFT exists, so only a completed enumeration is cached;
/// a PeerConnectionFactory made before Media Foundation could be queried then
/// still sees H.264 once it can.
EnumeratedChoice EnumeratedCached() {
  static std::mutex mutex;
  static EnumeratedChoice choice;
  static bool cached = false;
  std::lock_guard<std::mutex> lock(mutex);
  if (!cached) {
    bool failed = false;
    choice = EnumerateChoice(&failed);
    cached = choice.available || !failed;
  }
  return choice;
}

std::mutex g_probe_mutex;
ProbeResult g_probe;

std::atomic<uint64_t> g_activations{0};

bool SetTypeGuid(IMFMediaType* type,
                 const GUID& key,
                 const GUID& value,
                 const char* name,
                 std::string* error) {
  const HRESULT hr = type->SetGUID(key, value);
  if (SUCCEEDED(hr)) {
    return true;
  }
  *error = std::string("setting ") + name + " failed: " + HresultText(hr);
  return false;
}

bool SetTypeUInt32(IMFMediaType* type,
                   const GUID& key,
                   uint32_t value,
                   const char* name,
                   std::string* error) {
  const HRESULT hr = type->SetUINT32(key, value);
  if (SUCCEEDED(hr)) {
    return true;
  }
  *error = std::string("setting ") + name + " failed: " + HresultText(hr);
  return false;
}

bool SetTypeSize(IMFMediaType* type,
                 uint32_t width,
                 uint32_t height,
                 std::string* error) {
  const HRESULT hr = MFSetAttributeSize(type, MF_MT_FRAME_SIZE, width, height);
  if (SUCCEEDED(hr)) {
    return true;
  }
  *error = "setting MF_MT_FRAME_SIZE failed: " + HresultText(hr);
  return false;
}

bool SetTypeRatio(IMFMediaType* type,
                  const GUID& key,
                  uint32_t numerator,
                  uint32_t denominator,
                  const char* name,
                  std::string* error) {
  const HRESULT hr = MFSetAttributeRatio(type, key, numerator, denominator);
  if (SUCCEEDED(hr)) {
    return true;
  }
  *error = std::string("setting ") + name + " failed: " + HresultText(hr);
  return false;
}

/// One media type's size, frame rate and progressive mode, the attributes
/// every encoder MFT requires on an input or output type. A type returned by
/// GetInputAvailableType is adjusted in place; a fresh one is filled the same
/// way.
bool SetTypeGeometry(IMFMediaType* type,
                     uint32_t width,
                     uint32_t height,
                     uint32_t fps,
                     std::string* error) {
  if (!SetTypeSize(type, width, height, error) ||
      !SetTypeRatio(type, MF_MT_FRAME_RATE, fps, 1, "MF_MT_FRAME_RATE",
                    error) ||
      !SetTypeUInt32(type, MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive,
                     "MF_MT_INTERLACE_MODE", error) ||
      !SetTypeRatio(type, MF_MT_PIXEL_ASPECT_RATIO, 1, 1,
                    "MF_MT_PIXEL_ASPECT_RATIO", error)) {
    return false;
  }
  return true;
}

HRESULT SetH264OutputType(IMFTransform* transform,
                          uint32_t width,
                          uint32_t height,
                          uint32_t fps,
                          uint32_t bitrate_bps,
                          uint32_t level_idc,
                          std::string* error) {
  // The software MFT documents Base, Main and High; it may accept Constrained
  // Baseline too, so try that first and fall back. The SPS is patched to the
  // constrained bit anyway (see PatchConstrainedBaselineSps).
  const UINT32 profiles[] = {eAVEncH264VProfile_ConstrainedBase,
                             eAVEncH264VProfile_Base};
  HRESULT last = E_FAIL;
  std::string attempts;
  for (UINT32 profile : profiles) {
    Microsoft::WRL::ComPtr<IMFMediaType> type;
    HRESULT hr = MFCreateMediaType(type.ReleaseAndGetAddressOf());
    if (FAILED(hr)) {
      *error = "MFCreateMediaType failed: " + HresultText(hr);
      return hr;
    }
    if (!SetTypeGuid(type.Get(), MF_MT_MAJOR_TYPE, MFMediaType_Video,
                     "MF_MT_MAJOR_TYPE", error) ||
        !SetTypeGuid(type.Get(), MF_MT_SUBTYPE, MFVideoFormat_H264,
                     "MF_MT_SUBTYPE", error) ||
        !SetTypeUInt32(type.Get(), MF_MT_AVG_BITRATE, bitrate_bps,
                       "MF_MT_AVG_BITRATE", error) ||
        !SetTypeUInt32(type.Get(), MF_MT_INTERLACE_MODE,
                       MFVideoInterlace_Progressive, "MF_MT_INTERLACE_MODE",
                       error) ||
        !SetTypeUInt32(type.Get(), MF_MT_MPEG2_PROFILE, profile,
                       "MF_MT_MPEG2_PROFILE", error) ||
        // Semaphore patch: the MFT otherwise picks the level itself. Its
        // eAVEncH264VLevel values are the SPS level_idc (51 is 5.1).
        !SetTypeUInt32(type.Get(), MF_MT_MPEG2_LEVEL, level_idc,
                       "MF_MT_MPEG2_LEVEL", error) ||
        !SetTypeGeometry(type.Get(), width, height, fps, error)) {
      return E_FAIL;
    }
    hr = transform->SetOutputType(0, type.Get(), 0);
    if (SUCCEEDED(hr)) {
      return S_OK;
    }
    last = hr;
    if (!attempts.empty()) {
      attempts += "; ";
    }
    attempts += "profile " + std::to_string(profile) + ": " + HresultText(hr);
    RTC_LOG(LS_WARNING) << "Media Foundation: SetOutputType(H264, profile "
                        << profile << ") failed: " << HresultText(hr)
                        << "; trying the next profile";
  }
  *error = "SetOutputType(H264) failed: " + attempts;
  return last;
}

/// A fresh input type of `subtype` with the geometry the MFT needs.
HRESULT MakeInputType(const GUID& subtype,
                      uint32_t width,
                      uint32_t height,
                      uint32_t fps,
                      bool d3d,
                      Microsoft::WRL::ComPtr<IMFMediaType>* out,
                      std::string* error) {
  Microsoft::WRL::ComPtr<IMFMediaType> type;
  HRESULT hr = MFCreateMediaType(type.ReleaseAndGetAddressOf());
  if (FAILED(hr)) {
    *error = "MFCreateMediaType failed: " + HresultText(hr);
    return hr;
  }
  if (!SetTypeGuid(type.Get(), MF_MT_MAJOR_TYPE, MFMediaType_Video,
                   "MF_MT_MAJOR_TYPE", error) ||
      !SetTypeGuid(type.Get(), MF_MT_SUBTYPE, subtype, "MF_MT_SUBTYPE",
                   error) ||
      !SetTypeUInt32(type.Get(), MF_MT_DEFAULT_STRIDE, width,
                     "MF_MT_DEFAULT_STRIDE", error) ||
      !SetTypeGeometry(type.Get(), width, height, fps, error)) {
    return E_FAIL;
  }
  if (d3d) {
    // The MFT renders into the texture we hand it; this is what Chromium and
    // the Media Foundation samples ask for.
    if (!SetTypeUInt32(type.Get(), MF_SA_D3D11_BINDFLAGS,
                       D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE,
                       "MF_SA_D3D11_BINDFLAGS", error)) {
      return E_FAIL;
    }
  }
  *out = std::move(type);
  return S_OK;
}

/// I420 and IYUV are the same planar 4:2:0 layout but different GUIDs; the
/// H.264 encoder lists both.
bool IsI420Subtype(const GUID& subtype) {
  return IsEqualGUID(subtype, MFVideoFormat_I420) ||
         IsEqualGUID(subtype, MFVideoFormat_IYUV);
}

/// Tries one of the MFT's own input types, adjusted to our geometry.
HRESULT SetAvailableInputType(IMFTransform* transform,
                              uint32_t width,
                              uint32_t height,
                              uint32_t fps,
                              std::string* error) {
  HRESULT last = E_FAIL;
  for (DWORD index = 0;; ++index) {
    Microsoft::WRL::ComPtr<IMFMediaType> type;
    HRESULT hr = transform->GetInputAvailableType(
        0, index, type.ReleaseAndGetAddressOf());
    if (hr == MF_E_NO_MORE_TYPES || hr == E_NOTIMPL) {
      break;
    }
    if (FAILED(hr)) {
      last = hr;
      break;
    }
    GUID available = {};
    hr = type->GetGUID(MF_MT_SUBTYPE, &available);
    if (FAILED(hr)) {
      last = hr;
      continue;
    }
    if (!IsI420Subtype(available)) {
      continue;
    }
    if (!SetTypeUInt32(type.Get(), MF_MT_DEFAULT_STRIDE, width,
                       "MF_MT_DEFAULT_STRIDE", error) ||
        !SetTypeGeometry(type.Get(), width, height, fps, error)) {
      return E_FAIL;
    }
    hr = transform->SetInputType(0, type.Get(), 0);
    if (SUCCEEDED(hr)) {
      return S_OK;
    }
    last = hr;
  }
  return last;
}

HRESULT SetInputType(IMFTransform* transform,
                     uint32_t width,
                     uint32_t height,
                     uint32_t fps,
                     bool d3d,
                     std::string* error) {
  Microsoft::WRL::ComPtr<IMFMediaType> nv12;
  std::string nv12_error;
  HRESULT hr = MakeInputType(MFVideoFormat_NV12, width, height, fps, d3d, &nv12,
                             &nv12_error);
  if (SUCCEEDED(hr)) {
    hr = transform->SetInputType(0, nv12.Get(), 0);
    if (SUCCEEDED(hr)) {
      return S_OK;
    }
  }
  const HRESULT nv12_hr = hr;
  RTC_LOG(LS_WARNING) << "Media Foundation: SetInputType(NV12) failed: "
                      << HresultText(nv12_hr)
                      << "; trying I420 (the software MFT lists it)";
  if (d3d) {
    *error = "SetInputType(NV12) failed: " + HresultText(nv12_hr);
    if (!nv12_error.empty()) {
      *error += " (" + nv12_error + ")";
    }
    return nv12_hr;
  }

  // Microsoft's software MFT also takes I420/IYUV; some third-party software
  // MFTs list only one of them. Prefer a type the MFT offers, then construct
  // each subtype directly.
  *error = {};
  hr = SetAvailableInputType(transform, width, height, fps, error);
  if (SUCCEEDED(hr)) {
    return S_OK;
  }
  const HRESULT listed_hr = hr;
  const std::string listed_error = *error;
  std::string attempts;
  for (const GUID& subtype : {MFVideoFormat_I420, MFVideoFormat_IYUV}) {
    Microsoft::WRL::ComPtr<IMFMediaType> i420;
    *error = {};
    hr = MakeInputType(subtype, width, height, fps, d3d, &i420, error);
    if (SUCCEEDED(hr)) {
      hr = transform->SetInputType(0, i420.Get(), 0);
      if (SUCCEEDED(hr)) {
        return S_OK;
      }
    }
    if (!attempts.empty()) {
      attempts += "; ";
    }
    attempts += HresultText(hr);
    if (!error->empty()) {
      attempts += " (" + *error + ")";
    }
  }
  *error = "SetInputType(NV12) failed: " + HresultText(nv12_hr);
  if (!nv12_error.empty()) {
    *error += " (" + nv12_error + ")";
  }
  *error += "; SetInputType(I420/IYUV) failed: " + attempts +
            " (listed type: " + HresultText(listed_hr);
  if (!listed_error.empty()) {
    *error += " " + listed_error;
  }
  *error += ")";
  return hr;
}

bool SetCodecValue(ICodecAPI* api,
                   const GUID& property,
                   VARIANT value,
                   const char* name) {
  if (api == nullptr) {
    return false;
  }
  const HRESULT hr = api->SetValue(&property, &value);
  if (SUCCEEDED(hr)) {
    return true;
  }
  // Optional properties are commonly unimplemented; the encoder's default
  // stands. E_NOTIMPL and E_INVALIDARG are expected on Microsoft's software
  // MFT, so they are information, not a warning; both stay in the voice log.
  if (hr == E_NOTIMPL) {
    RTC_LOG(LS_INFO) << "Media Foundation: ICodecAPI " << name
                     << " not implemented: " << HresultText(hr)
                     << "; the MFT's default stands";
  } else {
    RTC_LOG(LS_WARNING) << "Media Foundation: ICodecAPI " << name
                        << " not taken: " << HresultText(hr)
                        << "; the MFT's default stands";
  }
  return false;
}

VARIANT UInt32Value(uint32_t value) {
  VARIANT variant;
  VariantInit(&variant);
  variant.vt = VT_UI4;
  variant.ulVal = value;
  return variant;
}

VARIANT BoolValue(bool value) {
  VARIANT variant;
  VariantInit(&variant);
  variant.vt = VT_BOOL;
  variant.boolVal = value ? VARIANT_TRUE : VARIANT_FALSE;
  return variant;
}

/// The frame rate property packs the numerator in the high 32 bits and the
/// denominator in the low 32 bits.
VARIANT RatioValue(uint32_t numerator, uint32_t denominator) {
  VARIANT variant;
  VariantInit(&variant);
  variant.vt = VT_UI8;
  variant.ullVal = (static_cast<ULONGLONG>(numerator) << 32) | denominator;
  return variant;
}

/// Properties that the documentation requires before SetOutputType
/// (rate control, B frames) or that shape the session (latency, GOP).
void ConfigureCodecApiBeforeTypes(ICodecAPI* api, uint32_t fps) {
  if (api == nullptr) {
    return;
  }
  SetCodecValue(api, CODECAPI_AVLowLatencyMode, BoolValue(true),
                "CODECAPI_AVLowLatencyMode");
  SetCodecValue(api, CODECAPI_AVEncCommonRealTime, BoolValue(true),
                "CODECAPI_AVEncCommonRealTime");
  SetCodecValue(api, CODECAPI_AVEncMPVDefaultBPictureCount, UInt32Value(0),
                "CODECAPI_AVEncMPVDefaultBPictureCount");
  // Zero lets the encoder choose a GOP, and the H.264 encoder then inserts
  // periodic IDRs of its own. Ask for an hour of pictures instead so the only
  // IDRs are the ones WebRTC requests; a huge value is refused by some MFTs.
  const uint64_t hour_of_frames =
      static_cast<uint64_t>(fps > 0 ? fps : 30) * 3600u;
  if (!SetCodecValue(api, CODECAPI_AVEncMPVGOPSize,
                     UInt32Value(static_cast<uint32_t>(
                         std::min<uint64_t>(hour_of_frames, 0xFFFFFFFEu))),
                     "CODECAPI_AVEncMPVGOPSize")) {
    SetCodecValue(api, CODECAPI_AVEncMPVGOPSize, UInt32Value(0xFFFFFFFFu),
                  "CODECAPI_AVEncMPVGOPSize (unbounded)");
  }
  // No keyframe from a scene change either; a share's only IDRs are the ones
  // WebRTC asks for.
  SetCodecValue(api, CODECAPI_AVEncMPVSceneDetection,
                UInt32Value(eAVEncMPVSceneDetection_None),
                "CODECAPI_AVEncMPVSceneDetection");
  SetCodecValue(api, CODECAPI_AVEncH264CABACEnable, BoolValue(false),
                "CODECAPI_AVEncH264CABACEnable");
  SetCodecValue(api, CODECAPI_AVEncCommonRateControlMode,
                UInt32Value(eAVEncCommonRateControlMode_CBR),
                "CODECAPI_AVEncCommonRateControlMode");
}

/// Properties that may change during the session.
void ConfigureCodecApiAfterTypes(ICodecAPI* api,
                                 uint32_t bitrate_bps,
                                 uint32_t fps) {
  if (api == nullptr) {
    return;
  }
  SetCodecValue(api, CODECAPI_AVEncCommonMeanBitRate, UInt32Value(bitrate_bps),
                "CODECAPI_AVEncCommonMeanBitRate");
  // A frame-rate change follows the encoder's SetRates, not a new media type.
  SetCodecValue(api, CODECAPI_AVEncVideoOutputFrameRate, RatioValue(fps, 1),
                "CODECAPI_AVEncVideoOutputFrameRate");
}

HRESULT Activate(IMFActivate* activate,
                 Microsoft::WRL::ComPtr<IMFTransform>* transform) {
  transform->Reset();
  g_activations.fetch_add(1, std::memory_order_relaxed);
  return activate->ActivateObject(
      __uuidof(IMFTransform),
      reinterpret_cast<void**>(transform->GetAddressOf()));
}

}  // namespace

namespace {

// MFStartup's result, written once by EnsureStarted.
HRESULT g_startup_result = E_FAIL;

// The last encoder failure. A few hundred bytes is enough for a step, an
// HRESULT and the MFT's name; anything longer is truncated.
constexpr size_t kMaxLastError = 512;
std::mutex g_last_error_mutex;
std::string g_last_error;

}  // namespace

bool EnsureStarted() {
  static std::once_flag once;
  std::call_once(once, [] {
    g_startup_result = MFStartup(MF_VERSION, MFSTARTUP_FULL);
    if (SUCCEEDED(g_startup_result)) {
      // MFStartup is reference counted; release it at process exit so the
      // platform threads go with the process.
      static MfShutdown shutdown;
      (void)shutdown;
    }
  });
  return SUCCEEDED(g_startup_result);
}

HRESULT StartupResult() {
  return g_startup_result;
}

std::string LastError() {
  std::lock_guard<std::mutex> lock(g_last_error_mutex);
  return g_last_error;
}

void ClearLastError() {
  std::lock_guard<std::mutex> lock(g_last_error_mutex);
  g_last_error.clear();
}

void SetLastError(const std::string& error) {
  std::lock_guard<std::mutex> lock(g_last_error_mutex);
  g_last_error = error.substr(0, kMaxLastError);
}

std::vector<EncoderSummary> Summaries() {
  std::vector<EncoderSummary> summaries;
  for (const auto& choice : ChoicesImpl(nullptr)) {
    EncoderSummary summary;
    summary.hardware = choice.hardware;
    summary.name = choice.name;
    summary.clsid = choice.clsid;
    summary.adapter = choice.adapter;
    summary.vendor_id = choice.vendor_id;
    summaries.push_back(std::move(summary));
  }
  return summaries;
}

void SetPreferredEncoder(const std::string& label,
                         const std::string& clsid,
                         uint32_t vendor_id,
                         const std::string& adapter) {
  std::lock_guard<std::mutex> lock(g_preferred_mutex);
  g_preferred_label = label;
  g_preferred_clsid = clsid;
  g_preferred_vendor_id = vendor_id;
  g_preferred_adapter = adapter;
  EncoderDiagnostic("video encoder: chosen \"" + label + "\" (" + clsid + ")");
}

void ClearPreferredEncoder() {
  std::lock_guard<std::mutex> lock(g_preferred_mutex);
  g_preferred_label.clear();
  g_preferred_clsid.clear();
  g_preferred_vendor_id = 0;
  g_preferred_adapter.clear();
}

bool IsPreferredChoice(const EncoderChoice& choice) {
  return MatchesPreferred(choice);
}

std::string PreferredLabel() {
  std::lock_guard<std::mutex> lock(g_preferred_mutex);
  return g_preferred_label;
}

EnumeratedChoice Enumerated() {
  return EnumeratedCached();
}

bool Available() {
  {
    std::lock_guard<std::mutex> lock(g_probe_mutex);
    if (g_probe.probed) {
      return g_probe.available;
    }
  }
  return EnumeratedCached().available;
}

bool Exists() {
  return EnumeratedCached().available;
}

std::string EncoderName() {
  {
    std::lock_guard<std::mutex> lock(g_probe_mutex);
    if (g_probe.probed) {
      return g_probe.encoder;
    }
  }
  return EnumeratedCached().name;
}

uint64_t ActivationCount() {
  return g_activations.load(std::memory_order_relaxed);
}

std::vector<EncoderChoice> Choices() {
  return ChoicesImpl(nullptr);
}

std::string DescribeChoice(const EncoderChoice& choice) {
  std::string text = "\"" + choice.name + "\"";
  if (!choice.hardware) {
    return text;
  }
  if (choice.has_adapter_luid) {
    text += " on adapter ";
    text += choice.adapter.empty() ? std::string("an unnamed adapter")
                                   : "\"" + choice.adapter + "\"";
    text += " (LUID " + choice.luid + ")";
  } else {
    text += " (no adapter LUID)";
  }
  return text;
}

bool ActivateChoice(const EncoderChoice& choice,
                    Microsoft::WRL::ComPtr<IMFTransform>* transform,
                    std::string* error) {
  // Test seam (documented in docs/mediafoundation-hardware-test.md): a Windows
  // CI runner has no hardware MFT, so this makes the hardware path fail on a
  // machine that has one too, proving that the encoder falls back to Microsoft's
  // software MFT and keeps sending H.264. Read on every call so a test can set
  // and clear it.
  if (choice.hardware) {
    // GetEnvironmentVariableW, not getenv: the test sets the variable with
    // Rust's std::env::set_var, which updates the process environment and the
    // CRT's copy is not guaranteed to see it.
    wchar_t value[8] = {};
    const DWORD length =
        GetEnvironmentVariableW(L"SEMAPHORE_MF_FORCE_HW_FAIL", value,
                                static_cast<DWORD>(std::size(value)));
    if (length > 0 && value[0] != L'0') {
      *error = "hardware path forced to fail by SEMAPHORE_MF_FORCE_HW_FAIL";
      return false;
    }
  }
  ScopedCom com;
  if (!com.ok()) {
    *error = "CoInitializeEx failed: " + HresultText(com.result());
    return false;
  }
  if (!EnsureStarted()) {
    *error = "MFStartup failed: " + HresultText(StartupResult());
    return false;
  }
  if (!choice.activate) {
    *error = "the enumerated MFT has no activation object (no HRESULT)";
    return false;
  }
  const HRESULT hr = Activate(choice.activate.Get(), transform);
  if (FAILED(hr) || !*transform) {
    *error = "ActivateObject failed: " + HresultText(hr);
    return false;
  }
  return true;
}

bool IsAsyncAndUnlock(IMFTransform* transform,
                      bool* async,
                      std::string* error) {
  *async = false;
  Microsoft::WRL::ComPtr<IMFAttributes> attributes;
  HRESULT hr = transform->GetAttributes(attributes.GetAddressOf());
  if (FAILED(hr) || !attributes) {
    *error = "GetAttributes failed: " + HresultText(hr);
    return false;
  }
  UINT32 is_async = 0;
  hr = attributes->GetUINT32(MF_TRANSFORM_ASYNC, &is_async);
  if (hr == MF_E_ATTRIBUTENOTFOUND) {
    return true;
  }
  if (FAILED(hr)) {
    *error = "GetUINT32(MF_TRANSFORM_ASYNC) failed: " + HresultText(hr);
    return false;
  }
  if (is_async == 0) {
    return true;
  }
  // An asynchronous MFT refuses SetInputType/SetOutputType until unlocked.
  hr = attributes->SetUINT32(MF_TRANSFORM_ASYNC_UNLOCK, TRUE);
  if (FAILED(hr)) {
    *error = "MF_TRANSFORM_ASYNC_UNLOCK failed: " + HresultText(hr);
    return false;
  }
  *async = true;
  return true;
}

bool CreateD3dDevice(const LUID* adapter_luid,
                     Microsoft::WRL::ComPtr<ID3D11Device>* device,
                     Microsoft::WRL::ComPtr<ID3D11DeviceContext>* context,
                     Microsoft::WRL::ComPtr<IMFDXGIDeviceManager>* manager,
                     std::string* error) {
  // The device must be on the MFT's own adapter: a hardware MFT given a device
  // manager from another GPU's adapter refuses MFT_MESSAGE_SET_D3D_MANAGER with
  // E_INVALIDARG. That is what happened when the device was always made on
  // D3D11's default adapter (the discrete GPU) while enumeration picked the
  // integrated GPU's MFT.
  Microsoft::WRL::ComPtr<IDXGIAdapter1> adapter;
  if (adapter_luid != nullptr) {
    Microsoft::WRL::ComPtr<IDXGIFactory1> factory;
    const HRESULT factory_hr =
        CreateDXGIFactory1(IID_PPV_ARGS(factory.GetAddressOf()));
    if (SUCCEEDED(factory_hr) && factory) {
      for (UINT index = 0;; ++index) {
        Microsoft::WRL::ComPtr<IDXGIAdapter1> candidate;
        if (factory->EnumAdapters1(index, candidate.GetAddressOf()) != S_OK ||
            !candidate) {
          break;
        }
        DXGI_ADAPTER_DESC1 desc = {};
        if (SUCCEEDED(candidate->GetDesc1(&desc)) &&
            SameLuid(desc.AdapterLuid, *adapter_luid)) {
          adapter = std::move(candidate);
          break;
        }
      }
    }
    if (!adapter) {
      *error = "no DXGI adapter for LUID " + LuidText(*adapter_luid);
      return false;
    }
  }

  // A hardware encoder MFT runs on textures; Media Foundation expects a D3D11
  // device manager made from a device created for video.
  UINT flags =
      D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT;
  const D3D_FEATURE_LEVEL levels[] = {
      D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1};
  // D3D11CreateDevice requires D3D_DRIVER_TYPE_UNKNOWN with an explicit
  // adapter, and a driver type with a null one.
  const D3D_DRIVER_TYPE driver_type =
      adapter ? D3D_DRIVER_TYPE_UNKNOWN : D3D_DRIVER_TYPE_HARDWARE;
  HRESULT hr = D3D11CreateDevice(
      adapter.Get(), driver_type, nullptr, flags, levels, ARRAYSIZE(levels),
      D3D11_SDK_VERSION, device->ReleaseAndGetAddressOf(), nullptr,
      context->ReleaseAndGetAddressOf());
  if (FAILED(hr)) {
    // Windows 7 rejects D3D_FEATURE_LEVEL_11_1 with E_INVALIDARG.
    const D3D_FEATURE_LEVEL fallback[] = {D3D_FEATURE_LEVEL_11_0,
                                          D3D_FEATURE_LEVEL_10_1};
    hr = D3D11CreateDevice(adapter.Get(), driver_type, nullptr, flags, fallback,
                           ARRAYSIZE(fallback), D3D11_SDK_VERSION,
                           device->ReleaseAndGetAddressOf(), nullptr,
                           context->ReleaseAndGetAddressOf());
  }
  if (FAILED(hr) || !*device || !*context) {
    *error = "D3D11CreateDevice failed: " + HresultText(hr);
    return false;
  }

  // Media Foundation and libwebrtc's encoder queue use the device from more
  // than one thread. D3D11 does not enable this itself.
  Microsoft::WRL::ComPtr<ID3D10Multithread> multithread;
  if (SUCCEEDED((*device)->QueryInterface(
          IID_PPV_ARGS(multithread.GetAddressOf()))) &&
      multithread) {
    if (!multithread->GetMultithreadProtected()) {
      multithread->SetMultithreadProtected(TRUE);
    }
  }

  UINT reset_token = 0;
  hr = MFCreateDXGIDeviceManager(&reset_token,
                                 manager->ReleaseAndGetAddressOf());
  if (FAILED(hr) || !*manager) {
    *error = "MFCreateDXGIDeviceManager failed: " + HresultText(hr);
    return false;
  }
  hr = (*manager)->ResetDevice(device->Get(), reset_token);
  if (FAILED(hr)) {
    *error = "IMFDXGIDeviceManager::ResetDevice failed: " + HresultText(hr);
    return false;
  }
  return true;
}

bool ConfigureEncoder(IMFTransform* transform,
                      uint32_t width,
                      uint32_t height,
                      uint32_t fps,
                      uint32_t bitrate_bps,
                      bool d3d,
                      uint32_t level_idc,
                      std::string* error) {
  // The low-latency mode is an MFT attribute, not a CodecAPI property; ask for
  // it before the media types. Not every MFT has it.
  Microsoft::WRL::ComPtr<IMFAttributes> attributes;
  HRESULT hr = transform->GetAttributes(attributes.GetAddressOf());
  if (SUCCEEDED(hr) && attributes) {
    hr = attributes->SetUINT32(MF_LOW_LATENCY, TRUE);
    if (FAILED(hr)) {
      RTC_LOG(LS_WARNING) << "Media Foundation: MF_LOW_LATENCY not taken: "
                          << HresultText(hr);
    }
  } else {
    RTC_LOG(LS_WARNING) << "Media Foundation: GetAttributes failed: "
                        << HresultText(hr);
  }

  // Rate control, B frames and GOP are read when the output type is set, so
  // they go first; not every MFT implements ICodecAPI, and encoding still
  // works without it.
  Microsoft::WRL::ComPtr<ICodecAPI> api;
  hr = transform->QueryInterface(IID_PPV_ARGS(api.GetAddressOf()));
  if (FAILED(hr) || !api) {
    RTC_LOG(LS_WARNING) << "Media Foundation: ICodecAPI unavailable ("
                        << HresultText(hr)
                        << "); the MFT's default rate control stands";
  }
  ConfigureCodecApiBeforeTypes(api.Get(), fps);

  hr = SetH264OutputType(transform, width, height, fps, bitrate_bps,
                         level_idc, error);
  if (FAILED(hr)) {
    return false;
  }
  hr = SetInputType(transform, width, height, fps, d3d, error);
  if (FAILED(hr)) {
    return false;
  }
  ConfigureCodecApiAfterTypes(api.Get(), bitrate_bps, fps);
  return true;
}

bool RenegotiateOutputType(IMFTransform* transform,
                           uint32_t level_idc,
                           std::string* error) {
  HRESULT last = E_FAIL;
  for (DWORD index = 0;; ++index) {
    Microsoft::WRL::ComPtr<IMFMediaType> type;
    HRESULT hr = transform->GetOutputAvailableType(
        0, index, type.ReleaseAndGetAddressOf());
    if (hr == MF_E_NO_MORE_TYPES || hr == E_NOTIMPL) {
      break;
    }
    if (hr == MF_E_TRANSFORM_TYPE_NOT_SET) {
      *error =
          "GetOutputAvailableType after MF_E_TRANSFORM_STREAM_CHANGE: "
          "the input type is not set: " +
          HresultText(hr);
      return false;
    }
    if (FAILED(hr)) {
      last = hr;
      break;
    }
    GUID subtype = {};
    hr = type->GetGUID(MF_MT_SUBTYPE, &subtype);
    if (FAILED(hr)) {
      last = hr;
      continue;
    }
    if (!IsEqualGUID(subtype, MFVideoFormat_H264)) {
      continue;
    }
    // Semaphore patch: keep the level InitEncode chose, not the MFT's default.
    hr = type->SetUINT32(MF_MT_MPEG2_LEVEL, level_idc);
    if (FAILED(hr)) {
      last = hr;
      continue;
    }
    hr = transform->SetOutputType(0, type.Get(), 0);
    if (SUCCEEDED(hr)) {
      return true;
    }
    last = hr;
  }
  *error = "SetOutputType after MF_E_TRANSFORM_STREAM_CHANGE failed: " +
           HresultText(last);
  return false;
}

ProbeResult Probe() {
  // One probe at a time: it creates devices and MFTs, and nothing else may
  // probe while it runs.
  static std::mutex probe_run_mutex;
  std::lock_guard<std::mutex> run_lock(probe_run_mutex);
  {
    std::lock_guard<std::mutex> lock(g_probe_mutex);
    if (g_probe.probed) {
      return g_probe;
    }
  }

  ProbeResult result;
  result.probed = true;

  ScopedCom com;
  if (!com.ok() || !EnsureStarted()) {
    result.report = "CoInitializeEx failed: " + HresultText(com.result()) +
                    "; MFStartup failed: " + HresultText(StartupResult());
  } else {
    {
      std::string report;
      // Every MFT, in the order the encoder would try them: each hardware MFT
      // on its own adapter (a device manager from another adapter is refused
      // with E_INVALIDARG), the other hardware MFTs, then software. A failure
      // names the MFT and adapter it was tried on and moves to the next.
      for (const EncoderChoice& choice : Choices()) {
        Microsoft::WRL::ComPtr<IMFTransform> transform;
        std::string error;
        const std::string described = DescribeChoice(choice);
        if (!ActivateChoice(choice, &transform, &error)) {
          RTC_LOG(LS_WARNING) << "Media Foundation: " << described << ": "
                              << error;
          report += described + ": " + error + "\n";
          continue;
        }

        bool async = false;
        if (!IsAsyncAndUnlock(transform.Get(), &async, &error)) {
          RTC_LOG(LS_WARNING) << "Media Foundation: " << described << ": "
                              << error;
          report += described + ": " + error + "\n";
          continue;
        }

        Microsoft::WRL::ComPtr<ID3D11Device> device;
        Microsoft::WRL::ComPtr<ID3D11DeviceContext> context;
        Microsoft::WRL::ComPtr<IMFDXGIDeviceManager> manager;
        if (choice.hardware) {
          const LUID* luid =
              choice.has_adapter_luid ? &choice.adapter_luid : nullptr;
          if (!CreateD3dDevice(luid, &device, &context, &manager, &error)) {
            // A hardware MFT without a D3D11 device cannot be fed; treat it as
            // unavailable so another hardware MFT or the software one gets the
            // share.
            RTC_LOG(LS_WARNING) << "Media Foundation: " << described << ": "
                                << error;
            report += described + ": " + error + "\n";
            continue;
          }
          const HRESULT d3d_hr = transform->ProcessMessage(
              MFT_MESSAGE_SET_D3D_MANAGER,
              reinterpret_cast<ULONG_PTR>(manager.Get()));
          if (FAILED(d3d_hr)) {
            const std::string step =
                "MFT_MESSAGE_SET_D3D_MANAGER failed: " + HresultText(d3d_hr);
            RTC_LOG(LS_WARNING) << "Media Foundation: " << described << ": "
                                << step;
            report += described + ": " + step + "\n";
            continue;
          }
        }

        // The same type negotiation and low-latency settings the encoder uses,
        // at a size every H.264 MFT accepts.
        if (!ConfigureEncoder(transform.Get(), 1280, 720, 30, 2'000'000,
                              choice.hardware,
                              livekit_ffi::h264_required_level_idc(
                                  1280, 720, 30, 2'000'000),
                              &error)) {
          RTC_LOG(LS_WARNING) << "Media Foundation: " << described << ": "
                              << error;
          report += described + ": " + error + "\n";
          continue;
        }

        result.available = true;
        result.hardware = choice.hardware;
        result.encoder = choice.name;
        result.report = (choice.hardware ? "hardware " : "software ") +
                        choice.name;
        if (async) {
          result.report += " (asynchronous)";
        }
        break;
      }
      if (!result.available) {
        result.report = "no usable H.264 encoder MFT\n" + report;
      }
    }
  }

  {
    std::lock_guard<std::mutex> lock(g_probe_mutex);
    g_probe = result;
  }
  return result;
}

ProbeResult ProbeState() {
  std::lock_guard<std::mutex> lock(g_probe_mutex);
  return g_probe;
}

bool ProbePending() {
  {
    std::lock_guard<std::mutex> lock(g_probe_mutex);
    if (g_probe.probed) {
      return false;
    }
  }
  return EnumeratedCached().available;
}

}  // namespace mediafoundation
}  // namespace livekit_ffi
