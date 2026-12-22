//! A large file is read as it goes, not held. Alone in its own binary: the allocator below counts
//! everything the process allocates, the fake server's side included.

// `GlobalAlloc` is unsafe to implement; this one only counts and forwards to the system's.
#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use semaphore_core::backend::{FileUpload, FilesBackend, SessionBackend, UploadSource};
use semaphore_core::model::FileBody;
use semaphore_fake_server::{FakeServer, ScenarioSource};
use semaphore_net::{ClientInfo, HttpBackend};

mod common;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let live = LIVE.fetch_add(layout.size(), Ordering::SeqCst) + layout.size();
        PEAK.fetch_max(live, Ordering::SeqCst);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::SeqCst);
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const SIZE: u64 = 256 * 1024 * 1024;
const MOST_MORE: usize = 32 * 1024 * 1024;

#[tokio::test(flavor = "multi_thread")]
async fn a_large_file_is_not_held_in_memory() {
    semaphore_net::install_crypto_provider();
    let server = FakeServer::start(ScenarioSource::Named("big-community"))
        .await
        .expect("the scenario loads");
    let backend = HttpBackend::new(Arc::new(common::Secrets::default()), ClientInfo::desktop());
    backend.set_server_url(server.base_url());
    backend
        .auth_controller_login(semaphore_wire::types::LoginRequestDto {
            username: "me".into(),
            password: "pw".into(),
        })
        .await
        .expect("signs in");
    server.set_count_uploads(true);

    let path = std::env::temp_dir().join(format!("semaphore-large-{}", uuid::Uuid::new_v4()));
    std::fs::File::create(&path).unwrap().set_len(SIZE).unwrap();
    let upload = FileUpload {
        filename: "large.mp4".into(),
        mime_type: "video/mp4".into(),
        source: UploadSource::new(FileBody::Path {
            path: path.clone(),
            delete_when_done: true,
        }),
        resource_type: semaphore_wire::enums::ResourceType::MessageAttachment,
        resource_id: Some("msg-14".into()),
    };

    let before = LIVE.load(Ordering::SeqCst);
    PEAK.store(before, Ordering::SeqCst);
    backend
        .file_upload_controller_upload_file(upload, Arc::new(|_| {}))
        .await
        .expect("uploads");
    let grew = PEAK.load(Ordering::SeqCst).saturating_sub(before);

    assert_eq!(server.upload_digests()[0].size, SIZE);
    assert!(
        grew < MOST_MORE,
        "{grew} bytes more at the peak for a {SIZE} byte file"
    );
    println!("peak growth: {grew} bytes for a {SIZE} byte file");
    assert!(!path.exists(), "the copy goes with the upload");
}
