// Semaphore patch: see include/livekit/network_filter.h.

#include "livekit/network_filter.h"

#include <algorithm>
#include <cstddef>
#include <string_view>

namespace livekit_ffi {

namespace {

bool all_of(std::string_view s, std::string_view allowed) {
  return !s.empty() && s.find_first_not_of(allowed) == std::string_view::npos;
}

bool strip_prefix(std::string_view& s, std::string_view prefix) {
  if (s.substr(0, prefix.size()) != prefix) {
    return false;
  }
  s.remove_prefix(prefix.size());
  return true;
}

// Whether one of the network's addresses is the one the default route sends
// from.
bool holds_default_address(const webrtc::NetworkManager& manager,
                           const webrtc::Network& network) {
  for (int family : {AF_INET, AF_INET6}) {
    webrtc::IPAddress address;
    if (!manager.GetDefaultLocalAddress(family, &address)) {
      continue;
    }
    for (const webrtc::InterfaceAddress& ip : network.GetIPs()) {
      if (static_cast<const webrtc::IPAddress&>(ip) == address) {
        return true;
      }
    }
  }
  return false;
}

}  // namespace

bool is_virtual_interface(const std::string& name) {
  constexpr std::string_view kDigits = "0123456789";
  std::string_view rest = name;
  if (rest == "docker_gwbridge" || strip_prefix(rest, "veth")) {
    return true;
  }
  if (strip_prefix(rest, "docker")) {
    return all_of(rest, kDigits);
  }
  if (strip_prefix(rest, "virbr")) {
    constexpr std::string_view kNic = "-nic";
    if (rest.size() > kNic.size() &&
        rest.substr(rest.size() - kNic.size()) == kNic) {
      rest.remove_suffix(kNic.size());
    }
    return all_of(rest, kDigits);
  }
  // "cni-podman" before "cni", which is its start.
  for (std::string_view prefix :
       {"podman", "cni-podman", "cni", "lxcbr", "lxdbr"}) {
    std::string_view number = name;
    if (strip_prefix(number, prefix) && all_of(number, kDigits)) {
      return true;
    }
  }
  if (strip_prefix(rest, "br-")) {
    return rest.size() == 12 && all_of(rest, "0123456789abcdef");
  }
  return false;
}

std::vector<bool> interfaces_to_keep(const std::vector<std::string>& names,
                                     const std::vector<bool>& keep_anyway) {
  std::vector<bool> keep(names.size());
  bool usable = false;
  for (size_t i = 0; i < names.size(); ++i) {
    keep[i] = (i < keep_anyway.size() && keep_anyway[i]) ||
              !is_virtual_interface(names[i]);
    usable = usable || (keep[i] && names[i] != "lo");
  }
  if (!usable) {
    std::fill(keep.begin(), keep.end(), true);
  }
  return keep;
}

rust::Vec<bool> keep_interfaces(const rust::Vec<rust::String>& names) {
  std::vector<std::string> owned;
  for (const rust::String& name : names) {
    owned.emplace_back(name.data(), name.size());
  }
  rust::Vec<bool> keep;
  for (bool k : interfaces_to_keep(owned, {})) {
    keep.push_back(k);
  }
  return keep;
}

std::vector<const webrtc::Network*> FilteredNetworkManager::GetNetworks() const {
  std::vector<const webrtc::Network*> all =
      webrtc::BasicNetworkManager::GetNetworks();
  std::vector<std::string> names;
  names.reserve(all.size());
  std::vector<bool> default_route;
  default_route.reserve(all.size());
  for (const webrtc::Network* network : all) {
    names.emplace_back(network->name());
    default_route.push_back(holds_default_address(*this, *network));
  }
  const std::vector<bool> keep = interfaces_to_keep(names, default_route);
  std::vector<const webrtc::Network*> kept;
  for (size_t i = 0; i < all.size(); ++i) {
    if (keep[i]) {
      kept.push_back(all[i]);
    }
  }
  return kept;
}

}  // namespace livekit_ffi
