// Semaphore patch: see mediafoundation_common.h.

#include "mediafoundation_common.h"

#include <algorithm>
#include <atomic>
#include <cstdio>
#include <cwchar>
#include <initializer_list>
#include <mutex>
#include <utility>
#include <vector>

#include "rtc_base/logging.h"

namespace livekit_ffi {
namespace mediafoundation {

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

std::string HresultText(HRESULT hr) {
  char buffer[24];
  std::snprintf(buffer, sizeof(buffer), "0x%08lx",
                static_cast<unsigned long>(hr));
  return buffer;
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

/// Every H.264 encoder MFT of one kind. Hardware MFTs are filtered out of the
/// software list and software MFTs out of the hardware list: MFTEnumEx's
/// HARDWARE flag adds hardware MFTs to the software ones rather than replacing
/// them.
std::vector<Microsoft::WRL::ComPtr<IMFActivate>> Enumerate(bool hardware) {
  std::vector<Microsoft::WRL::ComPtr<IMFActivate>> result;
  ScopedCom com;
  if (!com.ok() || !EnsureStarted()) {
    RTC_LOG(LS_WARNING) << "Media Foundation: CoInitializeEx/MFStartup failed: "
                        << HresultText(com.result());
    return result;
  }

  MFT_REGISTER_TYPE_INFO input = {MFMediaType_Video, MFVideoFormat_NV12};
  MFT_REGISTER_TYPE_INFO output = {MFMediaType_Video, MFVideoFormat_H264};
  UINT32 flags = MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT;
  if (hardware) {
    flags |= MFT_ENUM_FLAG_HARDWARE;
  }

  IMFActivate** activates = nullptr;
  UINT32 count = 0;
  const HRESULT hr = MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, flags, &input,
                               &output, &activates, &count);
  if (FAILED(hr)) {
    RTC_LOG(LS_WARNING) << "Media Foundation: MFTEnumEx failed: "
                        << HresultText(hr);
    return result;
  }

  for (UINT32 i = 0; i < count; ++i) {
    Microsoft::WRL::ComPtr<IMFActivate> activate;
    activate.Attach(activates[i]);
    if (activate && IsHardwareActivate(activate.Get()) == hardware) {
      result.push_back(std::move(activate));
    }
  }
  CoTaskMemFree(activates);
  return result;
}

EnumeratedChoice EnumerateChoice() {
  ScopedCom com;
  EnumeratedChoice choice;
  const auto hardware = Enumerate(true);
  if (!hardware.empty()) {
    choice.available = true;
    choice.hardware = true;
    choice.name = FriendlyName(hardware.front().Get());
    return choice;
  }

  auto software = Enumerate(false);
  if (software.empty()) {
    return choice;
  }
  // Prefer Microsoft's own encoder: the other software MFTs are installed by
  // applications and may be trial versions or worse.
  auto chosen = std::find_if(software.begin(), software.end(),
                             [](const Microsoft::WRL::ComPtr<IMFActivate>& a) {
                               return IsMicrosoftSoftwareEncoder(a.Get());
                             });
  if (chosen == software.end()) {
    chosen = software.begin();
  }
  choice.available = true;
  choice.hardware = false;
  choice.name = FriendlyName(chosen->Get());
  return choice;
}

const EnumeratedChoice& EnumeratedCached() {
  static const EnumeratedChoice choice = EnumerateChoice();
  return choice;
}

std::mutex g_probe_mutex;
ProbeResult g_probe;

std::atomic<uint64_t> g_activations{0};

HRESULT SetCodecValue(ICodecAPI* api, const GUID* property, VARIANT value) {
  if (api == nullptr) {
    return E_NOINTERFACE;
  }
  return api->SetValue(property, &value);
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
  variant.uhVal.QuadPart =
      (static_cast<ULONGLONG>(numerator) << 32) | denominator;
  return variant;
}

HRESULT SetH264OutputType(IMFTransform* transform,
                          uint32_t width,
                          uint32_t height,
                          uint32_t fps,
                          uint32_t bitrate_bps,
                          std::string* error) {
  const UINT32 profiles[] = {eAVEncH264VProfile_ConstrainedBase,
                             eAVEncH264VProfile_Base};
  HRESULT last = E_FAIL;
  for (UINT32 profile : profiles) {
    Microsoft::WRL::ComPtr<IMFMediaType> type;
    HRESULT hr = MFCreateMediaType(type.ReleaseAndGetAddressOf());
    if (FAILED(hr)) {
      *error = "MFCreateMediaType failed: " + HresultText(hr);
      return hr;
    }
    type->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
    type->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_H264);
    type->SetUINT32(MF_MT_AVG_BITRATE, bitrate_bps);
    type->SetUINT32(MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
    type->SetUINT32(MF_MT_MPEG2_PROFILE, profile);
    MFSetAttributeSize(type.Get(), MF_MT_FRAME_SIZE, width, height);
    MFSetAttributeRatio(type.Get(), MF_MT_FRAME_RATE, fps, 1);
    MFSetAttributeRatio(type.Get(), MF_MT_PIXEL_ASPECT_RATIO, 1, 1);
    hr = transform->SetOutputType(0, type.Get(), 0);
    if (SUCCEEDED(hr)) {
      return S_OK;
    }
    last = hr;
  }
  *error = "SetOutputType(H264) failed: " + HresultText(last);
  return last;
}

HRESULT SetNv12InputType(IMFTransform* transform,
                         uint32_t width,
                         uint32_t height,
                         uint32_t fps,
                         bool d3d,
                         std::string* error) {
  Microsoft::WRL::ComPtr<IMFMediaType> type;
  HRESULT hr = MFCreateMediaType(type.ReleaseAndGetAddressOf());
  if (FAILED(hr)) {
    *error = "MFCreateMediaType failed: " + HresultText(hr);
    return hr;
  }
  type->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
  type->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_NV12);
  type->SetUINT32(MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
  type->SetUINT32(MF_MT_DEFAULT_STRIDE, width);
  MFSetAttributeSize(type.Get(), MF_MT_FRAME_SIZE, width, height);
  MFSetAttributeRatio(type.Get(), MF_MT_FRAME_RATE, fps, 1);
  MFSetAttributeRatio(type.Get(), MF_MT_PIXEL_ASPECT_RATIO, 1, 1);
  if (d3d) {
    // The MFT renders into the texture we hand it; this is what Chromium and
    // the Media Foundation samples ask for.
    type->SetUINT32(MF_SA_D3D11_BINDFLAGS,
                    D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE);
  }
  hr = transform->SetInputType(0, type.Get(), 0);
  if (FAILED(hr)) {
    *error = "SetInputType(NV12) failed: " + HresultText(hr);
    return hr;
  }
  return S_OK;
}

HRESULT ConfigureCodecApi(IMFTransform* transform,
                          uint32_t bitrate_bps,
                          uint32_t fps) {
  Microsoft::WRL::ComPtr<ICodecAPI> api;
  HRESULT hr = transform->QueryInterface(IID_PPV_ARGS(api.GetAddressOf()));
  if (FAILED(hr) || !api) {
    return hr;
  }
  // Low latency, no B frames and no periodic IDR: a keyframe only when asked.
  SetCodecValue(api.Get(), &CODECAPI_AVLowLatencyMode, BoolValue(true));
  SetCodecValue(api.Get(), &CODECAPI_AVEncCommonRealTime, BoolValue(true));
  SetCodecValue(api.Get(), &CODECAPI_AVEncMPVDefaultBPictureCount,
                UInt32Value(0));
  SetCodecValue(api.Get(), &CODECAPI_AVEncMPVGOPSize, UInt32Value(0));
  // No keyframe from a scene change either; a share's only IDRs are the ones
  // WebRTC asks for.
  SetCodecValue(api.Get(), &CODECAPI_AVEncMPVSceneDetection,
                UInt32Value(eAVEncMPVSceneDetection_None));
  SetCodecValue(api.Get(), &CODECAPI_AVEncH264CABACEnable, BoolValue(false));
  SetCodecValue(api.Get(), &CODECAPI_AVEncCommonRateControlMode,
                UInt32Value(eAVEncCommonRateControlMode_CBR));
  SetCodecValue(api.Get(), &CODECAPI_AVEncCommonMeanBitRate,
                UInt32Value(bitrate_bps));
  // A frame-rate change follows the encoder's SetRates, not a new media type.
  SetCodecValue(api.Get(), &CODECAPI_AVEncVideoOutputFrameRate,
                RatioValue(fps, 1));
  return S_OK;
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

bool EnsureStarted() {
  static std::once_flag once;
  static HRESULT result = E_FAIL;
  std::call_once(once, [] {
    result = MFStartup(MF_VERSION, MFSTARTUP_FULL);
    if (SUCCEEDED(result)) {
      // MFStartup is reference counted; release it at process exit so the
      // platform threads go with the process.
      static MfShutdown shutdown;
      (void)shutdown;
    }
  });
  return SUCCEEDED(result);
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

bool ActivateEncoder(bool hardware,
                     Microsoft::WRL::ComPtr<IMFTransform>* transform,
                     std::string* name,
                     std::string* error) {
  ScopedCom com;
  if (!com.ok()) {
    *error = "CoInitializeEx failed: " + HresultText(com.result());
    return false;
  }
  if (!EnsureStarted()) {
    *error = "MFStartup failed";
    return false;
  }

  auto activates = Enumerate(hardware);
  if (activates.empty()) {
    *error = hardware ? "no hardware H.264 encoder MFT"
                      : "no software H.264 encoder MFT";
    return false;
  }

  // Prefer Microsoft's software encoder when this is the software list.
  if (!hardware) {
    auto chosen =
        std::find_if(activates.begin(), activates.end(),
                     [](const Microsoft::WRL::ComPtr<IMFActivate>& a) {
                       return IsMicrosoftSoftwareEncoder(a.Get());
                     });
    if (chosen != activates.end() && chosen != activates.begin()) {
      std::iter_swap(activates.begin(), chosen);
    }
  }

  HRESULT last = E_FAIL;
  for (const auto& activate : activates) {
    const HRESULT hr = Activate(activate.Get(), transform);
    if (SUCCEEDED(hr) && *transform) {
      *name = FriendlyName(activate.Get());
      return true;
    }
    last = hr;
  }
  *error = std::string("ActivateObject failed: ") + HresultText(last);
  return false;
}

bool IsAsyncAndUnlock(IMFTransform* transform, bool* async) {
  *async = false;
  Microsoft::WRL::ComPtr<IMFAttributes> attributes;
  HRESULT hr = transform->GetAttributes(attributes.GetAddressOf());
  if (FAILED(hr) || !attributes) {
    return false;
  }
  UINT32 is_async = 0;
  if (FAILED(attributes->GetUINT32(MF_TRANSFORM_ASYNC, &is_async)) ||
      is_async == 0) {
    return true;
  }
  // An asynchronous MFT refuses SetInputType/SetOutputType until unlocked.
  hr = attributes->SetUINT32(MF_TRANSFORM_ASYNC_UNLOCK, TRUE);
  if (FAILED(hr)) {
    return false;
  }
  *async = true;
  return true;
}

bool CreateD3dDevice(Microsoft::WRL::ComPtr<ID3D11Device>* device,
                     Microsoft::WRL::ComPtr<ID3D11DeviceContext>* context,
                     Microsoft::WRL::ComPtr<IMFDXGIDeviceManager>* manager,
                     std::string* error) {
  // A hardware encoder MFT runs on textures; Media Foundation expects a D3D11
  // device manager made from a device created for video.
  UINT flags =
      D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT;
  const D3D_FEATURE_LEVEL levels[] = {
      D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1};
  HRESULT hr = D3D11CreateDevice(
      nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr, flags, levels,
      ARRAYSIZE(levels), D3D11_SDK_VERSION, device->ReleaseAndGetAddressOf(),
      nullptr, context->ReleaseAndGetAddressOf());
  if (FAILED(hr)) {
    // Windows 7 rejects D3D_FEATURE_LEVEL_11_1 with E_INVALIDARG.
    const D3D_FEATURE_LEVEL fallback[] = {D3D_FEATURE_LEVEL_11_0,
                                          D3D_FEATURE_LEVEL_10_1};
    hr = D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr, flags,
                           fallback, ARRAYSIZE(fallback), D3D11_SDK_VERSION,
                           device->ReleaseAndGetAddressOf(), nullptr,
                           context->ReleaseAndGetAddressOf());
  }
  if (FAILED(hr) || !*device || !*context) {
    *error = "D3D11CreateDevice failed: " + HresultText(hr);
    return false;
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
                      std::string* error) {
  HRESULT hr =
      SetH264OutputType(transform, width, height, fps, bitrate_bps, error);
  if (FAILED(hr)) {
    return false;
  }
  hr = SetNv12InputType(transform, width, height, fps, d3d, error);
  if (FAILED(hr)) {
    return false;
  }
  // Not every MFT implements ICodecAPI; encoding still works without it.
  ConfigureCodecApi(transform, bitrate_bps, fps);
  return true;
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
    result.report =
        "CoInitializeEx/MFStartup failed: " + HresultText(com.result());
  } else {
    {
      std::string report;
      for (const bool hardware : {true, false}) {
        Microsoft::WRL::ComPtr<IMFTransform> transform;
        std::string name;
        std::string error;
        if (!ActivateEncoder(hardware, &transform, &name, &error)) {
          report += error + "\n";
          continue;
        }

        bool async = false;
        if (!IsAsyncAndUnlock(transform.Get(), &async)) {
          report += name + ": MF_TRANSFORM_ASYNC_UNLOCK failed\n";
          continue;
        }

        Microsoft::WRL::ComPtr<ID3D11Device> device;
        Microsoft::WRL::ComPtr<ID3D11DeviceContext> context;
        Microsoft::WRL::ComPtr<IMFDXGIDeviceManager> manager;
        if (hardware) {
          if (!CreateD3dDevice(&device, &context, &manager, &error)) {
            // A hardware MFT without a D3D11 device cannot be fed; treat it as
            // unavailable so the software MFT (or OpenH264) gets the share.
            report += name + ": " + error + "\n";
            continue;
          }
          transform->ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER,
                                    reinterpret_cast<ULONG_PTR>(manager.Get()));
        }

        // The same type negotiation and low-latency settings the encoder uses,
        // at a size every H.264 MFT accepts.
        if (!ConfigureEncoder(transform.Get(), 1280, 720, 30, 2'000'000,
                              hardware, &error)) {
          report += name + ": " + error + "\n";
          continue;
        }

        result.available = true;
        result.hardware = hardware;
        result.encoder = name;
        result.report = (hardware ? "hardware " : "software ") + name;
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
