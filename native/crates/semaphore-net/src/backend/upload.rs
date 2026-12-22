//! Sending one file: read as it goes, and watched so a stalled link fails while a slow one doesn't.

use std::io;
use std::sync::{Arc, Mutex};

use futures_util::stream::{self, BoxStream, StreamExt};
use semaphore_api::Client;
use semaphore_core::backend::{BackendResult, FileUpload, UploadProgress, UploadSource};
use semaphore_wire::types as wire;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::time::Instant;

use super::{Timeouts, convert, failure, timed_out};

/// How big each piece of an upload is, and so how often progress is heard.
const CHUNK: usize = 64 * 1024;

/// What the body stream and the watchdog share.
struct Watch {
    /// When the connection last took a piece.
    taken: Instant,
    /// The whole file has been taken.
    done: bool,
    /// Why reading the file failed, which the transport's own error wouldn't say.
    read_error: Option<String>,
}

type Shared = Arc<Mutex<Watch>>;

fn lock(watch: &Shared) -> std::sync::MutexGuard<'_, Watch> {
    watch
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One attempt. The file is opened and measured here, so a retry reads it again.
pub(super) async fn send(
    client: &Client,
    file: &FileUpload,
    progress: UploadProgress,
    timeouts: Timeouts,
) -> BackendResult<wire::FileUploadResponseDto> {
    let name = file.filename.as_str();
    let (length, pieces) = open(name, &file.source).await?;
    let watch: Shared = Arc::new(Mutex::new(Watch {
        taken: Instant::now(),
        done: length == 0,
        read_error: None,
    }));
    let heard = watch.clone();
    let mut sent = 0u64;
    let pieces = pieces.map(move |piece| {
        let mut watch = lock(&heard);
        match &piece {
            Ok(piece) => {
                sent += piece.len() as u64;
                watch.taken = Instant::now();
                watch.done = sent >= length;
                drop(watch);
                progress(sent);
            }
            Err(error) => watch.read_error = Some(error.to_string()),
        }
        piece
    });
    let request = async {
        match client
            .upload_file_streamed(
                &file.filename,
                &file.mime_type,
                length,
                pieces,
                &file.resource_type,
                file.resource_id.as_deref(),
            )
            .await
        {
            Ok(value) => Ok(value.into_inner()),
            Err(error) => Err(convert(error).await),
        }
    };
    let result = watched(request, &watch, timeouts).await;
    let read_error = lock(&watch).read_error.take();
    match (result, read_error) {
        (Err(_), Some(why)) => Err(failure(&format!("couldn't read {name}: {why}"))),
        (result, _) => result,
    }
}

/// Runs `request` until it answers, or the file stops being taken, or the answer to a file that
/// has all gone doesn't come.
async fn watched<T>(
    request: impl Future<Output = BackendResult<T>>,
    watch: &Shared,
    timeouts: Timeouts,
) -> BackendResult<T> {
    let deadline = || {
        let watch = lock(watch);
        let (limit, why) = if watch.done {
            (timeouts.upload_reply, "the server didn't answer the upload")
        } else {
            (timeouts.upload_stall, "the upload stalled")
        };
        (watch.taken + limit, why)
    };
    let mut request = std::pin::pin!(request);
    loop {
        let (until, _) = deadline();
        tokio::select! {
            result = &mut request => return result,
            () = tokio::time::sleep_until(until) => {
                let (until, why) = deadline();
                if until <= Instant::now() {
                    return Err(timed_out(why));
                }
            }
        }
    }
}

type Pieces = BoxStream<'static, io::Result<Vec<u8>>>;

/// The length to send and the pieces that make it up.
async fn open(name: &str, source: &UploadSource) -> BackendResult<(u64, Pieces)> {
    match source {
        UploadSource::Bytes(bytes) => {
            let bytes = bytes.clone();
            let length = bytes.len();
            let pieces = stream::iter(0..length.div_ceil(CHUNK)).map(move |index| {
                let start = index * CHUNK;
                Ok(bytes[start..(start + CHUNK).min(length)].to_vec())
            });
            Ok((length as u64, pieces.boxed()))
        }
        UploadSource::File(local) => {
            let unreadable = |error: io::Error| failure(&format!("couldn't read {name}: {error}"));
            let file = tokio::fs::File::open(&local.path)
                .await
                .map_err(unreadable)?;
            let meta = file.metadata().await.map_err(unreadable)?;
            if !meta.is_file() {
                return Err(unreadable(io::Error::other("not a file")));
            }
            Ok((meta.len(), read_exactly(file, meta.len()).boxed()))
        }
    }
}

/// `length` bytes of `file` and no more; one that ends early is an error.
fn read_exactly<R>(file: R, length: u64) -> impl stream::Stream<Item = io::Result<Vec<u8>>>
where
    R: AsyncRead + Unpin + Send + 'static,
{
    stream::try_unfold((file, length), |(mut file, left)| async move {
        if left == 0 {
            return Ok(None);
        }
        let mut piece = vec![0; usize::try_from(left).unwrap_or(CHUNK).min(CHUNK)];
        let read = file.read(&mut piece).await?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the file changed while it was uploading",
            ));
        }
        piece.truncate(read);
        Ok(Some((piece, (file, left - read as u64))))
    })
}
