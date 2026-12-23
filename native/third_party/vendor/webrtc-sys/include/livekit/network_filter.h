// Semaphore patch: leave container and VM bridge interfaces out of ICE
// gathering on Linux (Semaphore Chat #1200).

#pragma once

#include <memory>
#include <string>
#include <vector>

#include "api/environment/environment.h"
#include "rtc_base/network.h"
#include "rtc_base/socket_factory.h"
#include "rust/cxx.h"

namespace livekit_ffi {

// True for the names Docker (docker0, docker_gwbridge, br-<12 hex>, veth*),
// libvirt (virbr0, virbr0-nic), Podman and CNI (podman0, cni-podman0, cni0) and
// LXC/LXD (lxcbr0, lxdbr0) give their interfaces. A plain `br-lan` or `br0`
// can be a machine's only real network, so those are not matched.
bool is_virtual_interface(const std::string& name);

// One flag per name: whether to gather candidates on it. A name flagged in
// `keep_anyway` (it holds the default route's address) is kept whatever it is.
// Keeps every name if dropping the virtual ones would leave nothing but
// loopback, which ICE ignores.
std::vector<bool> interfaces_to_keep(const std::vector<std::string>& names,
                                     const std::vector<bool>& keep_anyway);

// `interfaces_to_keep` for Rust, so the tests can call it.
rust::Vec<bool> keep_interfaces(const rust::Vec<rust::String>& names);

// libwebrtc's own network manager, minus the virtual interfaces. Its two
// built-in filters don't fit: the adapter type mask would hit real networks,
// and the ignore list takes exact names, which veth and br- names don't have.
class FilteredNetworkManager : public webrtc::BasicNetworkManager {
 public:
  FilteredNetworkManager(const webrtc::Environment& env,
                         webrtc::SocketFactory* socket_factory)
      : webrtc::BasicNetworkManager(env, socket_factory) {}

  std::vector<const webrtc::Network*> GetNetworks() const override;
};

}  // namespace livekit_ffi
