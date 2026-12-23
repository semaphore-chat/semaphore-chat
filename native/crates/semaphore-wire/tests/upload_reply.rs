//! Decodes upload replies recorded from the real backend.
//!
//! `data/upload-replies.json` was written by `backend/test/file-upload-wire-contract.e2e-spec.ts`
//! run with `RECORD_WIRE_PAYLOADS=1`, then copied here unedited. Record it again the same way
//! rather than editing it: hand-written replies once carried fields the server never sends.

use semaphore_wire::FileUploadResponseDto;

#[test]
fn every_recorded_upload_reply_decodes() {
    let replies: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("data/upload-replies.json")).expect("JSON");
    assert_eq!(replies.len(), 3);
    for (name, reply) in replies {
        serde_json::from_value::<FileUploadResponseDto>(reply)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    }
}
