// Semaphore patch: shared Media Foundation H.264 encoder plumbing (Windows
// only).
//
// Enumerates H.264 encoder MFTs without activating one (so a call's start does
// no GPU work), activates the best one when an encoder is created or a screen
// share starts, and reports what the last probe found. See
// src/mediafoundation.rs and third_party/PATCHES.md.

#ifndef MEDIAFOUNDATION_MEDIAFOUNDATION_COMMON_H_
#define MEDIAFOUNDATION_MEDIAFOUNDATION_COMMON_H_

#include <cstdint>
#include <string>
#include <vector>

#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
// clang-format off
#include <windows.h>
#include <objbase.h>
#include <d3d11.h>
#include <strmif.h>
#include <oleauto.h>
#include <codecapi.h>
#include <mfapi.h>
#include <mferror.h>
#include <mfidl.h>
#include <mftransform.h>
#include <wmcodecdsp.h>
#include <wrl/client.h>
// clang-format on

namespace livekit_ffi {
namespace mediafoundation {

/// One H.264 encoder MFT that enumeration found, with the graphics adapter it
/// runs on. Hardware MFTs are tied to a vendor adapter: giving one a D3D11
/// device manager made on another adapter fails MFT_MESSAGE_SET_D3D_MANAGER
/// with E_INVALIDARG, so the device must be created on this adapter.
struct EncoderChoice {
  bool hardware = false;
  /// The MFT's friendly name ("NVIDIA H.264 Encoder MFT").
  std::string name;
  /// The MFT's CLSID ("{...}"), stable across reboots; empty if unknown.
  std::string clsid;
  /// The DXGI adapter that drives the MFT, when enumeration could tell.
  std::string adapter;
  /// That adapter's PCI vendor id (0x10de NVIDIA, 0x8086 Intel, 0x1002 AMD),
  /// or 0 when unknown. Stable across reboots, unlike the LUID.
  uint32_t vendor_id = 0;
  /// That adapter's LUID as "0x%08lx:0x%08lx" (low:high), empty if unknown.
  std::string luid;
  LUID adapter_luid = {};
  /// False for software MFTs and when MFTEnumEx could not report an adapter
  /// (it has no LUID support): the device then goes on the default adapter,
  /// the pre-MFTEnum2 behaviour.
  bool has_adapter_luid = false;
  /// The activation object; nothing is activated until ActivateChoice.
  Microsoft::WRL::ComPtr<IMFActivate> activate;
};

/// What enumeration says about this machine without activating anything.
struct EnumeratedChoice {
  bool available = false;
  bool hardware = false;
  /// The MFT that would be tried first ("NVIDIA H.264 Encoder MFT"), empty
  /// if none.
  std::string name;
  /// Every MFT enumeration found, for the log: hardware ones with their
  /// adapter's description and LUID, then the software one.
  std::string devices;
};

/// Every H.264 encoder MFT, in the order to try them: the hardware MFTs of the
/// adapter DXGI lists first (normally the one the desktop runs on), the other
/// hardware MFTs after them, and the software MFTs last (Microsoft's own
/// first). A fresh enumeration each call; nothing is activated.
std::vector<EncoderChoice> Choices();

/// "\"name\" on adapter \"description\" (LUID 0x...:0x...)", or just the name
/// for a software MFT and "name (no adapter LUID)" when DXGI could not tie a
/// hardware MFT to one.
std::string DescribeChoice(const EncoderChoice& choice);

/// What the Video encoder setting lists: one MFT, without its activation
/// object. Nothing is activated.
struct EncoderSummary {
  bool hardware = false;
  std::string name;
  std::string clsid;
  std::string adapter;
  uint32_t vendor_id = 0;
};

/// The share-start probe's result. `probed` is false before it ran.
struct ProbeResult {
  bool probed = false;
  bool available = false;
  bool hardware = false;
  std::string encoder;
  std::string report;
};

/// An HRESULT as "0x%08lx", for logs and reports.
std::string HresultText(HRESULT hr);

/// Starts Media Foundation once per process (MFShutdown at exit). COM must be
/// initialized on the calling thread first.
bool EnsureStarted();

/// MFStartup's result: E_FAIL before [`EnsureStarted`] runs.
HRESULT StartupResult();

/// The last encoder failure, as "step: 0x... (software MFT \"...\")", bounded
/// to a few hundred bytes. Empty before one. The H.264 encoder clears it in
/// InitEncode and records every fatal failure (and a refused keyframe request).
std::string LastError();
void ClearLastError();
void SetLastError(const std::string& error);

/// Enumerates H.264 encoder MFTs, hardware first, and caches the result. No
/// MFT is activated: no GPU work.
EnumeratedChoice Enumerated();

/// Every H.264 encoder MFT, fresh from the registry, without activating one.
std::vector<EncoderSummary> Summaries();

/// The MFT the Video encoder setting picked: tried first by `Choices`, then
/// the automatic order if it fails. `clsid` is matched exactly, and
/// `vendor_id` or `adapter` identifies the GPU when the machine has two; an
/// empty `clsid` or no match leaves the automatic order alone.
void SetPreferredEncoder(const std::string& label,
                         const std::string& clsid,
                         uint32_t vendor_id,
                         const std::string& adapter);
void ClearPreferredEncoder();

/// Whether `choice` is the preferred MFT, for the fallback log.
bool IsPreferredChoice(const EncoderChoice& choice);

/// The preferred MFT's label, empty when none is set.
std::string PreferredLabel();

/// Whether an encoder is usable: what the probe found once it has run,
/// otherwise what enumeration says.
bool Available();

/// Whether an H.264 encoder MFT exists, from the registry only: the probe is
/// ignored, so a share that could not start a probe does not hide H.264 from
/// the codec list. Activates nothing.
bool Exists();

/// The encoder's friendly name for [`Available`], empty if none.
std::string EncoderName();

/// Activates and configures the best H.264 encoder MFT once per process; later
/// calls return the first result. Blocking: it creates a D3D11 device for a
/// hardware MFT.
ProbeResult Probe();

/// What [`Probe`] found, without probing.
ProbeResult ProbeState();

/// Whether [`Probe`] has anything left to do: an MFT exists and it hasn't run.
bool ProbePending();

/// Successful and failed `IMFActivate::ActivateObject` calls so far. Tests use
/// it to prove that factory creation activates nothing.
uint64_t ActivationCount();

/// Activates one enumerated choice. `hardware` choices honour the
/// SEMAPHORE_MF_FORCE_HW_FAIL test seam, so a test can prove the fallback.
bool ActivateChoice(const EncoderChoice& choice,
                    Microsoft::WRL::ComPtr<IMFTransform>* transform,
                    std::string* error);

/// Sets an NV12 (or I420/IYUV when the MFT rejects NV12) input type and an
/// H.264 Constrained Baseline output type, and the low-latency CodecAPI
/// settings. For an asynchronous MFT this must run after the async unlock.
bool ConfigureEncoder(IMFTransform* transform,
                      uint32_t width,
                      uint32_t height,
                      uint32_t fps,
                      uint32_t bitrate_bps,
                      bool d3d,
                      uint32_t level_idc,
                      std::string* error);

/// Re-negotiates the output type after MF_E_TRANSFORM_STREAM_CHANGE: picks an
/// H.264 type from GetOutputAvailableType, sets its level to `level_idc` and
/// sets it. `error` says which step failed and its HRESULT when false.
bool RenegotiateOutputType(IMFTransform* transform,
                           uint32_t level_idc,
                           std::string* error);

/// Whether the transform is asynchronous, and unlocks it
/// (MF_TRANSFORM_ASYNC_UNLOCK) when it is.
bool IsAsyncAndUnlock(IMFTransform* transform, bool* async, std::string* error);

/// Creates a D3D11 video device and its Media Foundation device manager. With
/// `adapter_luid` non-null the device is created on that DXGI adapter (the one
/// the MFT belongs to); null asks D3D11 for the default adapter.
bool CreateD3dDevice(const LUID* adapter_luid,
                     Microsoft::WRL::ComPtr<ID3D11Device>* device,
                     Microsoft::WRL::ComPtr<ID3D11DeviceContext>* context,
                     Microsoft::WRL::ComPtr<IMFDXGIDeviceManager>* manager,
                     std::string* error);

}  // namespace mediafoundation
}  // namespace livekit_ffi

#endif  // MEDIAFOUNDATION_MEDIAFOUNDATION_COMMON_H_
