#ifndef VAAPI_DISPLAY_DRM_H_
#define VAAPI_DISPLAY_DRM_H_

#include <stdio.h>
#include <va/va.h>

#include <string>
#include <vector>

namespace livekit_ffi {

// Semaphore patch: whether VA-API can encode H.264 Constrained Baseline here,
// found by `ProbeVaapi` and only by it. Nothing else opens a VA display before
// the probe has found a device: the encoder factory lists no format until then.
enum class VaapiState { kNotProbed, kAvailable, kUnavailable };

struct VaapiProbeResult {
  VaapiState state = VaapiState::kNotProbed;
  // The render node that encodes ("/dev/dri/renderD129"), if any.
  std::string device;
  // The driver's vendor string, if a device was found.
  std::string vendor;
  // The largest H.264 frame the driver takes (VAConfigAttribMaxPictureWidth and
  // MaxPictureHeight), when it says; 0 otherwise. A screen share's top layer is capped to it.
  uint32_t max_width = 0;
  uint32_t max_height = 0;
  // One line per render node: what was found, or why it was skipped.
  std::string report;
};

// Probes once per process; later calls return the first result. Render nodes
// driven by `nvidia-drm` are skipped before `vaInitialize`: NVIDIA's VA driver
// builds a CUDA context there (hundreds of MiB of VRAM, a thread and about
// 100 MB of RSS for the rest of the process) and only decodes anyway.
// libva and libva-drm are dlopened (never linked); without them VA-API is
// unavailable.
VaapiProbeResult ProbeVaapi();

// What the probe found, without probing.
VaapiProbeResult VaapiProbeState();

// Whether the probe is likely to find an encoder, from files alone: a render
// node whose kernel driver is i915, xe, amdgpu or radeon (read from sysfs, the
// device is not opened), and a VA driver for it installed. Loads no library and
// opens no device, so the encoder factory may ask when a call starts; its peer
// connections can only offer what the factory lists then. Computed once.
// `reason` (optional) says what was found.
bool VaapiLikely(std::string* reason = nullptr);

// VaapiLikely for a given sysfs class folder ("/sys/class/drm"), VA driver
// folders and LIBVA_DRIVER_NAME (empty: unset), not cached. For tests.
bool VaapiLikelyIn(const std::string& sys_class_drm,
                   const std::vector<std::string>& driver_dirs,
                   const std::string& driver_name,
                   std::string* reason);

// One render node that could encode with VA-API, from files alone: its
// /dev/dri path and the kernel driver behind it. Nothing is opened or loaded.
struct VaapiNode {
  std::string device;
  std::string kernel_driver;
};

// Every render node a VA driver could serve here, in /dev/dri order. For the
// Video encoder setting's list; a share still probes for real.
std::vector<VaapiNode> VaapiCandidates();

// The render node `ProbeVaapi` tries first, if it is among the candidates.
// Empty (the default) keeps the /dev/dri order. Set before the probe runs; a
// node that fails falls through to the others.
void SetVaapiPreferredDevice(const std::string& device);

// VAAPI drm display wrapper class
class VaapiDisplayDrm {
 public:
  VaapiDisplayDrm() = default;
  VaapiDisplayDrm(const VaapiDisplayDrm&) = delete;
  ~VaapiDisplayDrm();

  // Opens the render node the probe found. Fails if the probe found none, or
  // hasn't run.
  bool Open();

  // Check if the VAAPI display is open
  bool isOpen() const;

  // Close the VAAPI display
  void Close();

  // Get the VAAPI display handle
  VADisplay display() const { return va_display_; }

 private:
  VADisplay va_display_ = nullptr;
  int drm_fd_ = -1;
};

}  // namespace livekit_ffi

#endif  // VAAPI_DISPLAY_DRM_H_
