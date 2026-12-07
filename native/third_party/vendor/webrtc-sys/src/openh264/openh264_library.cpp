// Semaphore patch: see openh264_library.h.

#include "openh264_library.h"

#include <atomic>
#include <mutex>
#include <stdexcept>
#include <string>

#if defined(_WIN32)
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#else
#include <dlfcn.h>
#endif

#include "rtc_base/logging.h"
#include "wels/codec_ver.h"

namespace livekit_ffi {

namespace {

std::mutex g_load_mutex;
std::atomic<const OpenH264Api*> g_api{nullptr};

#if defined(_WIN32)
using LibraryHandle = HMODULE;

LibraryHandle OpenLibrary(const std::string& path, std::string* error) {
  int length = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path.data(),
                                   static_cast<int>(path.size()), nullptr, 0);
  if (length <= 0) {
    *error = "the path is not valid UTF-8";
    return nullptr;
  }
  std::wstring wide(static_cast<size_t>(length), L'\0');
  MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path.data(),
                      static_cast<int>(path.size()), wide.data(), length);
  // A full path, and its own folder for any dependency: never the search path.
  HMODULE module = LoadLibraryExW(wide.c_str(), nullptr,
                                  LOAD_WITH_ALTERED_SEARCH_PATH);
  if (!module) {
    *error = "LoadLibraryExW failed with error " +
             std::to_string(static_cast<unsigned long>(GetLastError()));
  }
  return module;
}

void* Symbol(LibraryHandle library, const char* name) {
  return reinterpret_cast<void*>(GetProcAddress(library, name));
}

void CloseLibrary(LibraryHandle library) {
  FreeLibrary(library);
}
#else
using LibraryHandle = void*;

LibraryHandle OpenLibrary(const std::string& path, std::string* error) {
  // RTLD_LOCAL: its symbols never resolve anyone else's.
  void* library = dlopen(path.c_str(), RTLD_NOW | RTLD_LOCAL);
  if (!library) {
    const char* reason = dlerror();
    *error = reason ? reason : "dlopen failed";
  }
  return library;
}

void* Symbol(LibraryHandle library, const char* name) {
  return dlsym(library, name);
}

void CloseLibrary(LibraryHandle library) {
  dlclose(library);
}
#endif

}  // namespace

std::string LoadOpenH264(const std::string& path) {
  std::lock_guard<std::mutex> lock(g_load_mutex);
  if (const OpenH264Api* loaded = g_api.load()) {
    if (loaded->path == path) {
      return loaded->version;
    }
    throw std::runtime_error("OpenH264 is already loaded from " +
                             loaded->path);
  }
  if (path.empty()) {
    throw std::runtime_error("no OpenH264 library path");
  }

  std::string error;
  LibraryHandle library = OpenLibrary(path, &error);
  if (!library) {
    throw std::runtime_error("cannot load " + path + ": " + error);
  }

  auto create = reinterpret_cast<int (*)(ISVCEncoder**)>(
      Symbol(library, "WelsCreateSVCEncoder"));
  auto destroy = reinterpret_cast<void (*)(ISVCEncoder*)>(
      Symbol(library, "WelsDestroySVCEncoder"));
  auto get_version = reinterpret_cast<void (*)(OpenH264Version*)>(
      Symbol(library, "WelsGetCodecVersionEx"));
  if (!create || !destroy || !get_version) {
    CloseLibrary(library);
    throw std::runtime_error(path + " is not an OpenH264 library");
  }

  OpenH264Version version{};
  get_version(&version);
  std::string version_string = std::to_string(version.uMajor) + "." +
                               std::to_string(version.uMinor) + "." +
                               std::to_string(version.uRevision);
  if (version.uMajor != OPENH264_MAJOR || version.uMinor != OPENH264_MINOR) {
    CloseLibrary(library);
    throw std::runtime_error(
        "OpenH264 " + version_string + " is not the expected " +
        std::to_string(OPENH264_MAJOR) + "." + std::to_string(OPENH264_MINOR));
  }

  // Never freed: encoders hold pointers into the library until the process
  // ends, and the library stays mapped as long as they might.
  auto* api = new OpenH264Api{create, destroy, version_string, path};
  g_api.store(api);
  RTC_LOG(LS_INFO) << "OpenH264 " << version_string << " loaded from " << path;
  return version_string;
}

const OpenH264Api* LoadedOpenH264() {
  return g_api.load();
}

}  // namespace livekit_ffi
