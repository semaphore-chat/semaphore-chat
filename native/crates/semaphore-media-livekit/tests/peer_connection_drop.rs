//! Dropping a peer connection closes it (`third_party/PATCHES.md`). No server needed.

use livekit::webrtc::MediaType;
use livekit::webrtc::peer_connection::PeerConnectionState;
use livekit::webrtc::peer_connection_factory::{PeerConnectionFactory, RtcConfiguration};
use livekit::webrtc::rtp_transceiver::{RtpTransceiverDirection, RtpTransceiverInit};
use std::sync::mpsc;

#[test]
fn a_dropped_connection_is_closed() {
    let factory = PeerConnectionFactory::default();
    let peer = factory
        .create_peer_connection(RtcConfiguration::default())
        .expect("a peer connection");
    let transceiver = peer
        .add_transceiver_for_media(
            MediaType::Audio,
            RtpTransceiverInit {
                direction: RtpTransceiverDirection::RecvOnly,
                stream_ids: Vec::new(),
                send_encodings: Vec::new(),
            },
        )
        .expect("a transceiver");
    let (send, closed) = mpsc::channel();
    peer.on_connection_state_change(Some(Box::new(move |state| {
        if state == PeerConnectionState::Closed {
            let _ = send.send(());
        }
    })));
    drop(peer);
    assert!(closed.try_recv().is_ok(), "dropping it did not close it");
    drop(transceiver);
}
