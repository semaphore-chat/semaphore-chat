//! Which sections of an offer get the start-bitrate hint (`x-google-start-bitrate`): the video we
//! send, and nothing else. Without it our first share or camera starts at libwebrtc's 300 kbps; in
//! the sections we receive on, it makes libwebrtc rebuild the video we are watching
//! (`tests/share_while_watching.rs`). Why it is patched: `third_party/PATCHES.md`.

use livekit::rtc_engine::munge_senders_start_bitrate;

const SESSION: &str = "v=0\no=- 0 0 IN IP4 127.0.0.1\ns=-\nt=0 0\na=group:BUNDLE 0 1 2 3 4 5\n";
const AUDIO: &str = "m=audio 9 UDP/TLS/RTP/SAVPF 111\na=mid:4\na=sendonly\n\
                     a=rtpmap:111 opus/48000/2\na=fmtp:111 minptime=10;useinbandfec=1\n";
const DATA: &str = "m=application 9 UDP/DTLS/SCTP webrtc-datachannel\na=mid:5\na=sctp-port:5000\n";

/// A video section: VP8 has no parameters of its own, H.264 does. RTX must stay as it is.
fn video(mid: u32, direction: &str) -> String {
    format!(
        "m=video 9 UDP/TLS/RTP/SAVPF 96 97 98\na=mid:{mid}\na={direction}\n\
         a=rtpmap:96 VP8/90000\na=rtpmap:97 rtx/90000\na=fmtp:97 apt=96\n\
         a=rtpmap:98 H264/90000\na=fmtp:98 packetization-mode=1\n"
    )
}

fn video_with_hint(mid: u32, direction: &str) -> String {
    format!(
        "m=video 9 UDP/TLS/RTP/SAVPF 96 97 98\na=mid:{mid}\na={direction}\n\
         a=rtpmap:96 VP8/90000\na=fmtp:96 x-google-start-bitrate=900\n\
         a=rtpmap:97 rtx/90000\na=fmtp:97 apt=96\n\
         a=rtpmap:98 H264/90000\na=fmtp:98 packetization-mode=1;x-google-start-bitrate=900\n"
    )
}

/// Checks `sections` with LF and with CRLF, byte for byte.
fn munges(sections: &[&str], expected: &[&str]) {
    for eol in ["\n", "\r\n"] {
        let sdp = sections.concat().replace('\n', eol);
        let expected = expected.concat().replace('\n', eol);
        assert_eq!(munge_senders_start_bitrate(&sdp, 900), expected, "{eol:?}");
    }
}

#[test]
fn only_the_video_we_send_gets_the_hint() {
    munges(
        &[
            SESSION,
            &video(0, "recvonly"),
            &video(1, "sendonly"),
            &video(2, "inactive"),
            &video(3, "sendrecv"),
            AUDIO,
            DATA,
        ],
        &[
            SESSION,
            &video(0, "recvonly"),
            &video_with_hint(1, "sendonly"),
            &video(2, "inactive"),
            &video_with_hint(3, "sendrecv"),
            AUDIO,
            DATA,
        ],
    );
}

#[test]
fn an_offer_that_sends_no_video_is_unchanged() {
    let sections = [
        SESSION,
        &video(0, "recvonly"),
        &video(1, "inactive"),
        AUDIO,
        DATA,
    ];
    munges(&sections, &sections);
}
