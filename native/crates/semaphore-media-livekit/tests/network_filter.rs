//! The ICE interface filter of our `webrtc-sys` patch (#1200): no candidates on
//! container or VM bridge interfaces.
//!
//! The name rule runs here as a unit test. That the peer connection factory
//! uses it needs interfaces with those names, which this container has not:
//! `proof/test-ice-interfaces.sh` makes them in a private network namespace and
//! runs the ignored test below there.
#![cfg(target_os = "linux")]

use std::collections::BTreeSet;
use std::sync::mpsc;
use std::time::Duration;

use livekit::webrtc::peer_connection::OfferOptions;
use livekit::webrtc::peer_connection_factory::{PeerConnectionFactory, RtcConfiguration};
use webrtc_sys::network_filter::ffi::keep_interfaces;

/// The names of `names` that ICE gathers on.
fn kept<'a>(names: &[&'a str]) -> Vec<&'a str> {
    let owned = names.iter().map(|name| name.to_string()).collect();
    let keep = keep_interfaces(&owned);
    assert_eq!(keep.len(), names.len());
    names
        .iter()
        .zip(keep)
        .filter_map(|(name, keep)| keep.then_some(*name))
        .collect()
}

#[test]
fn container_and_vm_bridges_are_left_out() {
    for name in [
        "docker0",
        "docker1",
        "docker_gwbridge",
        "veth1a2b3c4",
        "virbr0",
        "virbr12",
        "virbr0-nic",
        "br-0123456789ab",
        "podman0",
        "podman12",
        "cni-podman0",
        "cni0",
        "lxcbr0",
        "lxdbr0",
    ] {
        assert_eq!(kept(&["eth0", name]), ["eth0"], "{name}");
    }
}

#[test]
fn real_loopback_and_vpn_interfaces_are_kept() {
    let names = [
        "eth0",
        "enp5s0",
        "wlan0",
        "br0",
        "br-lan",
        "br-0123",
        "br-0123456789abc",
        "br-0123456789aB",
        "tun0",
        "wg0",
        "tailscale0",
        "lo",
        "docker",
        "dockerlan",
        "virbr",
        "virbr-nic",
        "podman",
        "podmanlan",
        "cni",
        "cni-podman",
        "cni-wan",
        "cniwan0",
        "lxcbr",
        "lxdbr",
        "lxdbr0a",
        // A Docker bridge with a name of its own: nothing to tell it by.
        "wdocker0",
    ];
    assert_eq!(kept(&names), names);
}

#[test]
fn nothing_but_virtual_interfaces_keeps_them_all() {
    for names in [
        &["docker0"][..],
        &["docker0", "veth1a2b3c4"][..],
        // ICE ignores loopback, so it alone is nothing to gather on.
        &["lo", "br-0123456789ab"][..],
    ] {
        assert_eq!(kept(names), names);
    }
    assert!(kept(&[]).is_empty());
}

/// The addresses of the host candidates a new peer connection gathers.
async fn candidate_addresses() -> BTreeSet<String> {
    let factory = PeerConnectionFactory::default();
    let peer = factory
        .create_peer_connection(RtcConfiguration::default())
        .unwrap();
    let (tx, rx) = mpsc::channel();
    peer.on_ice_candidate(Some(Box::new(move |candidate| {
        let line = candidate.candidate();
        if let Some(address) = line.split_whitespace().nth(4) {
            let _ = tx.send(address.to_string());
        }
    })));
    let _channel = peer
        .create_data_channel("probe", Default::default())
        .unwrap();
    let offer = peer.create_offer(OfferOptions::default()).await.unwrap();
    peer.set_local_description(offer).await.unwrap();

    // Host candidates arrive at once; the gathering state never said it was complete here, so
    // stop at the first quiet spell.
    let mut addresses = BTreeSet::new();
    let mut wait = Duration::from_secs(20);
    while let Ok(address) = rx.recv_timeout(wait) {
        addresses.insert(address);
        wait = Duration::from_secs(3);
    }
    peer.close();
    addresses
}

#[tokio::test]
#[ignore = "needs made-up interfaces: proof/test-ice-interfaces.sh"]
async fn candidates_come_from_the_expected_interfaces() {
    let expected: BTreeSet<String> = std::env::var("SEMAPHORE_ICE_ADDRESSES")
        .expect("SEMAPHORE_ICE_ADDRESSES")
        .split(',')
        .map(str::to_string)
        .collect();
    assert_eq!(candidate_addresses().await, expected);
}
