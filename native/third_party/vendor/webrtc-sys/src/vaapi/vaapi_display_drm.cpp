#include "vaapi_display_drm.h"

#include <dirent.h>
#include <errno.h>
#include <dlfcn.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <unistd.h>

#include <algorithm>
#include <mutex>
#include <vector>

#ifdef IN_LIBVA
#include "va/drm/va_drm.h"
#else
#include <va/va_drm.h>
#endif

#include "rtc_base/logging.h"

namespace {

// Semaphore patch: whether the display can encode H.264 Constrained Baseline
// (the only profile the app sends). Upstream checked High, Main and CB in turn
// but, starting from CB, only ever looked at CB; this says so.
// The H.264 Constrained Baseline encoder entrypoint the driver offers, if any.
bool ConstrainedBaselineEntrypoint(VADisplay va_display, VAEntrypoint* found) {
  const int max_entrypoints = vaMaxNumEntrypoints(va_display);
  if (max_entrypoints <= 0) {
    return false;
  }
  std::vector<VAEntrypoint> entrypoints(max_entrypoints);
  int count = max_entrypoints;
  if (vaQueryConfigEntrypoints(va_display, VAProfileH264ConstrainedBaseline,
                               entrypoints.data(),
                               &count) != VA_STATUS_SUCCESS) {
    return false;
  }
  for (int i = 0; i < count; i++) {
    if (entrypoints[i] == VAEntrypointEncSlice ||
        entrypoints[i] == VAEntrypointEncSliceLP) {
      *found = entrypoints[i];
      return true;
    }
  }
  return false;
}

// The largest frame the H.264 encoder takes (VAConfigAttribMaxPictureWidth and
// MaxPictureHeight). 0 when the driver doesn't say, which leaves the level as the only cap.
void H264MaxPictureSize(VADisplay va_display,
                        VAEntrypoint entrypoint,
                        uint32_t* max_width,
                        uint32_t* max_height) {
  VAConfigAttrib attribs[2] = {};
  attribs[0].type = VAConfigAttribMaxPictureWidth;
  attribs[1].type = VAConfigAttribMaxPictureHeight;
  if (vaGetConfigAttributes(va_display, VAProfileH264ConstrainedBaseline,
                            entrypoint, attribs, 2) != VA_STATUS_SUCCESS) {
    return;
  }
  if (attribs[0].value != VA_ATTRIB_NOT_SUPPORTED) {
    *max_width = attribs[0].value;
  }
  if (attribs[1].value != VA_ATTRIB_NOT_SUPPORTED) {
    *max_height = attribs[1].value;
  }
}

// The kernel's DRM_IOCTL_VERSION (drm.h), spelled out so no libdrm header or
// library is needed. The ABI has not changed since DRM began.
struct DrmVersion {
  int version_major;
  int version_minor;
  int version_patchlevel;
  size_t name_len;
  char* name;
  size_t date_len;
  char* date;
  size_t desc_len;
  char* desc;
};
constexpr unsigned long kDrmIoctlVersion = _IOWR('d', 0x00, DrmVersion);

// The DRM driver behind `fd` ("i915", "xe", "amdgpu", "nvidia-drm"), or "".
// One ioctl: no driver library is loaded and no GPU context is made.
std::string DrmDriverName(int fd) {
  char name[64] = {};
  DrmVersion version = {};
  version.name_len = sizeof(name) - 1;
  version.name = name;
  if (ioctl(fd, kDrmIoctlVersion, &version) != 0) {
    return std::string();
  }
  return std::string(name, strnlen(name, sizeof(name)));
}

// /dev/dri/renderD*, in order.
std::vector<std::string> RenderNodes() {
  std::vector<std::string> nodes;
  DIR* dir = opendir("/dev/dri");
  if (!dir) {
    return nodes;
  }
  while (dirent* entry = readdir(dir)) {
    if (strncmp(entry->d_name, "renderD", 7) == 0) {
      nodes.push_back(std::string("/dev/dri/") + entry->d_name);
    }
  }
  closedir(dir);
  std::sort(nodes.begin(), nodes.end());
  return nodes;
}

bool LibraryLoads(const char* name) {
  void* handle = dlopen(name, RTLD_LAZY);
  if (!handle) {
    return false;
  }
  dlclose(handle);
  return true;
}

// The VA drivers that may serve a kernel driver, by file stem
// (<stem>_drv_video.so). Mesa's radeonsi covers amdgpu and radeon.
std::vector<std::string> VaDriversFor(const std::string& kernel_driver) {
  if (kernel_driver == "i915") {
    return {"iHD", "i965"};
  }
  if (kernel_driver == "xe") {
    return {"iHD"};
  }
  if (kernel_driver == "amdgpu" || kernel_driver == "radeon") {
    return {"radeonsi"};
  }
  return {};
}

// Whether libva may load `driver_name` (LIBVA_DRIVER_NAME, "" when unset) for
// a node on `kernel_driver`. A name that isn't that node's VA driver says no:
// on a hybrid laptop, LIBVA_DRIVER_NAME=nvidia must not load NVIDIA's VA
// driver on the Intel node.
bool VaDriverNameFits(const std::string& kernel_driver,
                      const std::string& driver_name) {
  if (driver_name.empty()) {
    return true;
  }
  const std::vector<std::string> drivers = VaDriversFor(kernel_driver);
  return std::find(drivers.begin(), drivers.end(), driver_name) !=
         drivers.end();
}

std::string DriverNameEnv() {
  const char* name = getenv("LIBVA_DRIVER_NAME");
  return name ? name : "";
}

// Opens `path` as a VA display: `*fd` and the display, or false. Never opens
// a node on nvidia-drm. `skipped` says why a node was passed over.
bool OpenNode(const std::string& path,
              int* fd,
              VADisplay* display,
              std::string* skipped) {
  *fd = open(path.c_str(), O_RDWR | O_CLOEXEC);
  if (*fd < 0) {
    *skipped = std::string("can't open: ") + strerror(errno);
    return false;
  }
  const std::string driver = DrmDriverName(*fd);
  if (driver == "nvidia-drm") {
    *skipped = "nvidia-drm, skipped before vaInitialize";
    close(*fd);
    *fd = -1;
    return false;
  }
  const std::string driver_name = DriverNameEnv();
  if (!VaDriverNameFits(driver, driver_name)) {
    *skipped = "DRM driver " + driver + ": LIBVA_DRIVER_NAME=" + driver_name +
               " is not its VA driver, skipped before vaInitialize";
    close(*fd);
    *fd = -1;
    return false;
  }
  *display = vaGetDisplayDRM(*fd);
  if (!*display) {
    *skipped = "DRM driver " + driver + ": no VA display";
    close(*fd);
    *fd = -1;
    return false;
  }
  vaSetErrorCallback(*display, NULL, NULL);
  vaSetInfoCallback(*display, NULL, NULL);
  int major = 0;
  int minor = 0;
  const VAStatus status = vaInitialize(*display, &major, &minor);
  if (status != VA_STATUS_SUCCESS) {
    *skipped = "DRM driver " + driver + ": vaInitialize: " + vaErrorStr(status);
    vaTerminate(*display);
    *display = nullptr;
    close(*fd);
    *fd = -1;
    return false;
  }
  return true;
}

// Where libva looks for drivers when LIBVA_DRIVERS_PATH is unset: its
// built-in path differs by distribution, so every common one.
std::vector<std::string> DefaultVaDriverDirs() {
  return {
      "/usr/lib/x86_64-linux-gnu/dri",  // Debian, Ubuntu
      "/usr/lib64/dri",                 // Fedora, openSUSE
      "/usr/lib64/dri-nonfree",         // Fedora: intel-media-driver
      "/usr/lib64/dri-freeworld",       // Fedora: RPM Fusion's Mesa
      "/usr/lib/dri",                   // Arch
      "/usr/local/lib/dri",
      "/usr/local/lib/x86_64-linux-gnu/dri",
      "/usr/lib/x86_64-linux-gnu/GL/default/lib/dri",  // Flatpak
  };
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

bool FileExists(const std::string& path) {
  return access(path.c_str(), R_OK) == 0;
}

std::mutex g_probe_mutex;
livekit_ffi::VaapiProbeResult g_probe;

// The node the Video encoder setting picked, for the next ProbeVaapi. Empty
// keeps the /dev/dri order.
std::mutex g_preferred_mutex;
std::string g_preferred_device;

// Whether a VA driver for `kernel_driver` is installed in `driver_dirs`, and
// its path when it is. No library is loaded.
bool VaDriverInstalled(const std::string& kernel_driver,
                       const std::string& driver_name,
                       const std::vector<std::string>& driver_dirs,
                       std::string* installed) {
  std::vector<std::string> va_drivers = VaDriversFor(kernel_driver);
  if (va_drivers.empty() || !VaDriverNameFits(kernel_driver, driver_name)) {
    return false;
  }
  if (!driver_name.empty()) {
    va_drivers = {driver_name};
  }
  for (const std::string& va_driver : va_drivers) {
    for (const std::string& folder : driver_dirs) {
      const std::string file = folder + "/" + va_driver + "_drv_video.so";
      if (FileExists(file)) {
        *installed = file;
        return true;
      }
    }
  }
  return false;
}

// The kernel driver behind /sys/class/drm/<node>, or "".
std::string SysfsKernelDriver(const std::string& node) {
  const std::string link = std::string("/sys/class/drm/") + node + "/device/driver";
  char target[4096];
  const ssize_t length = readlink(link.c_str(), target, sizeof(target) - 1);
  if (length <= 0) {
    return std::string();
  }
  target[length] = '\0';
  const char* slash = strrchr(target, '/');
  return slash ? slash + 1 : target;
}

livekit_ffi::VaapiProbeResult Probe() {
  livekit_ffi::VaapiProbeResult result;
  result.state = livekit_ffi::VaapiState::kUnavailable;
  // Before any va* call: they go through lazy-load stubs that abort the
  // process if the library is missing.
  if (!LibraryLoads("libva.so.2") || !LibraryLoads("libva-drm.so.2")) {
    result.report = "libva.so.2 or libva-drm.so.2 is not installed";
    return result;
  }
  std::vector<std::string> nodes = RenderNodes();
  if (nodes.empty()) {
    result.report = "no render node in /dev/dri";
    return result;
  }
  {
    std::lock_guard<std::mutex> lock(g_preferred_mutex);
    if (!g_preferred_device.empty()) {
      const auto it = std::find(nodes.begin(), nodes.end(), g_preferred_device);
      if (it != nodes.end()) {
        std::rotate(nodes.begin(), it, it + 1);
        result.report += "chosen render node first: " + g_preferred_device + "\n";
      } else {
        result.report += "chosen render node " + g_preferred_device +
                         " is not present; using /dev/dri order\n";
      }
    }
  }
  for (const std::string& path : nodes) {
    int fd = -1;
    VADisplay display = nullptr;
    std::string skipped;
    if (!OpenNode(path, &fd, &display, &skipped)) {
      result.report += path + ": " + skipped + "\n";
      continue;
    }
    const char* vendor = vaQueryVendorString(display);
    const std::string vendor_string = vendor ? vendor : "";
    VAEntrypoint entrypoint = VAEntrypointEncSlice;
    const bool encodes = ConstrainedBaselineEntrypoint(display, &entrypoint);
    if (encodes) {
      H264MaxPictureSize(display, entrypoint, &result.max_width,
                         &result.max_height);
    }
    vaTerminate(display);
    close(fd);
    if (!encodes) {
      result.report += path + ": " + vendor_string +
                       ": no H.264 Constrained Baseline encoder\n";
      continue;
    }
    result.report += path + ": " + vendor_string + ": encodes H.264\n";
    result.state = livekit_ffi::VaapiState::kAvailable;
    result.device = path;
    result.vendor = vendor_string;
    break;
  }
  return result;
}

}  // namespace

namespace livekit_ffi {

VaapiProbeResult ProbeVaapi() {
  std::lock_guard<std::mutex> lock(g_probe_mutex);
  if (g_probe.state == VaapiState::kNotProbed) {
    g_probe = Probe();
    RTC_LOG(LS_INFO) << "VA-API probe: "
                     << (g_probe.state == VaapiState::kAvailable
                             ? "H.264 on " + g_probe.device
                             : std::string("unavailable"))
                     << "\n"
                     << g_probe.report;
  }
  return g_probe;
}

VaapiProbeResult VaapiProbeState() {
  std::lock_guard<std::mutex> lock(g_probe_mutex);
  return g_probe;
}

bool VaapiLikelyIn(const std::string& sys_class_drm,
                   const std::vector<std::string>& driver_dirs,
                   const std::string& driver_name,
                   std::string* reason) {
  std::string found;
  bool likely = false;
  DIR* dir = opendir(sys_class_drm.c_str());
  if (!dir) {
    if (reason) {
      *reason = "no " + sys_class_drm;
    }
    return false;
  }
  std::vector<std::string> nodes;
  while (dirent* entry = readdir(dir)) {
    if (strncmp(entry->d_name, "renderD", 7) == 0) {
      nodes.push_back(entry->d_name);
    }
  }
  closedir(dir);
  std::sort(nodes.begin(), nodes.end());
  for (const std::string& node : nodes) {
    // device/driver links to the kernel driver's folder; its name is the
    // driver's. Reading the link touches no device.
    const std::string link = sys_class_drm + "/" + node + "/device/driver";
    char target[4096];
    const ssize_t length = readlink(link.c_str(), target, sizeof(target) - 1);
    if (length <= 0) {
      found += node + ": no driver link\n";
      continue;
    }
    target[length] = '\0';
    const char* slash = strrchr(target, '/');
    const std::string kernel_driver = slash ? slash + 1 : target;
    std::vector<std::string> va_drivers = VaDriversFor(kernel_driver);
    if (va_drivers.empty()) {
      found += node + ": " + kernel_driver + ", no VA-API encoder expected\n";
      continue;
    }
    if (!VaDriverNameFits(kernel_driver, driver_name)) {
      found += node + ": " + kernel_driver + ", LIBVA_DRIVER_NAME=" +
               driver_name + " is not its VA driver\n";
      continue;
    }
    if (!driver_name.empty()) {
      va_drivers = {driver_name};
    }
    std::string installed;
    for (const std::string& va_driver : va_drivers) {
      for (const std::string& folder : driver_dirs) {
        const std::string file = folder + "/" + va_driver + "_drv_video.so";
        if (FileExists(file)) {
          installed = file;
          break;
        }
      }
      if (!installed.empty()) {
        break;
      }
    }
    if (installed.empty()) {
      found += node + ": " + kernel_driver + ", no VA driver installed\n";
      continue;
    }
    found += node + ": " + kernel_driver + ", " + installed + "\n";
    likely = true;
    break;
  }
  if (reason) {
    *reason = nodes.empty() ? "no render node" : found;
  }
  return likely;
}

std::vector<VaapiNode> VaapiCandidates() {
  std::vector<VaapiNode> candidates;
  const char* paths = getenv("LIBVA_DRIVERS_PATH");
  const std::vector<std::string> dirs =
      paths && *paths ? SplitPath(paths) : DefaultVaDriverDirs();
  const std::string driver_name = DriverNameEnv();
  for (const std::string& path : RenderNodes()) {
    const std::string node = path.substr(path.find_last_of('/') + 1);
    const std::string kernel_driver = SysfsKernelDriver(node);
    std::string installed;
    if (!VaDriverInstalled(kernel_driver, driver_name, dirs, &installed)) {
      continue;
    }
    candidates.push_back({path, kernel_driver});
  }
  return candidates;
}

void SetVaapiPreferredDevice(const std::string& device) {
  std::lock_guard<std::mutex> lock(g_preferred_mutex);
  g_preferred_device = device;
}

bool VaapiLikely(std::string* reason) {
  static std::once_flag once;
  static bool likely = false;
  static std::string why;
  std::call_once(once, [] {
    const char* paths = getenv("LIBVA_DRIVERS_PATH");
    const std::vector<std::string> dirs = paths && *paths
                                              ? SplitPath(paths)
                                              : DefaultVaDriverDirs();
    likely = VaapiLikelyIn("/sys/class/drm", dirs, DriverNameEnv(), &why);
  });
  if (reason) {
    *reason = why;
  }
  return likely;
}

VaapiDisplayDrm::~VaapiDisplayDrm() {
  Close();
}

bool VaapiDisplayDrm::Open() {
  Close();
  const VaapiProbeResult probe = VaapiProbeState();
  if (probe.state != VaapiState::kAvailable) {
    RTC_LOG(LS_ERROR) << "VA-API display requested before the probe found one";
    return false;
  }
  std::string skipped;
  if (!OpenNode(probe.device, &drm_fd_, &va_display_, &skipped)) {
    RTC_LOG(LS_ERROR) << "Failed to open VA display " << probe.device << ": "
                      << skipped;
    va_display_ = nullptr;
    return false;
  }
  return true;
}

bool VaapiDisplayDrm::isOpen() const {
  return va_display_ != nullptr;
}

void VaapiDisplayDrm::Close() {
  if (va_display_) {
    vaTerminate(va_display_);
    va_display_ = nullptr;
  }
  if (drm_fd_ >= 0) {
    close(drm_fd_);
    drm_fd_ = -1;
  }
}

}  // namespace livekit_ffi
