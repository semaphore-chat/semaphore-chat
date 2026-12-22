//! Sending one file: read as it goes, and watched so a stalled link fails while a slow one doesn't.

use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

use futures_util::stream::{self, BoxStream, StreamExt};
use semaphore_api::Client;
use semaphore_core::backend::{
    BackendError, BackendResult, FileUpload, UploadProgress, UploadSource,
};
use semaphore_wire::types as wire;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::time::Instant;

use super::{Timeouts, failure, timed_out};

/// How big each piece of an upload is, and so how often progress is heard.
const CHUNK: usize = 64 * 1024;

/// The most read into memory of a file that claims to be empty and isn't (`/proc`, some FUSE
/// mounts), whose length can't be told before it is read.
const UNSIZED_MAX: u64 = 100 * 1024 * 1024;

/// What the body stream and the watchdog share.
struct Watch {
    /// When the connection last took a piece.
    taken: Instant,
    /// The whole file has been taken.
    done: bool,
    /// Why reading the file failed, which the transport's own error wouldn't say.
    read_error: Option<String>,
    /// The attempt has its answer, or was given up: its body sends and reports nothing more.
    over: bool,
}

/// Marks the attempt over, however it ends.
struct Ending(Shared);

impl Drop for Ending {
    fn drop(&mut self) {
        lock(&self.0).over = true;
    }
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
    // Opening can hang (a network drive that went away), and nothing is being taken yet.
    let (length, pieces) = tokio::time::timeout(timeouts.upload_stall, open(name, &file.source))
        .await
        .map_err(|_| timed_out(&format!("couldn't read {name}: it didn't respond")))??;
    let watch: Shared = Arc::new(Mutex::new(Watch {
        taken: Instant::now(),
        done: length == 0,
        read_error: None,
        over: false,
    }));
    let _ending = Ending(watch.clone());
    let heard = watch.clone();
    let mut sent = 0u64;
    let pieces = pieces.map(move |piece| {
        let mut watch = lock(&heard);
        // An answer can come before the body has gone (a 401): the connection would go on sending
        // it beside the retry. An error here ends it. The lock is held over `progress`, so none
        // is reported after the attempt is marked over.
        if watch.over {
            return Err(io::Error::other("the upload has already been answered"));
        }
        match &piece {
            Ok(piece) => {
                sent += piece.len() as u64;
                watch.taken = Instant::now();
                watch.done = sent >= length;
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
            Err(error) => Err(refusal(error).await),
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

/// The server's refusal. One with nothing to say for itself (a proxy's page, or no body at all)
/// gets words of ours.
async fn refusal(error: semaphore_api::Error<()>) -> BackendError {
    let error = semaphore_api::error::from_progenitor_without_page(error).await;
    let message = match error.message {
        message if !message.is_empty() => message,
        _ if error.status == 413 => "The file is too large for this server".into(),
        _ => "The upload was interrupted. Try again.".into(),
    };
    BackendError {
        status: error.status,
        code: error.code,
        message,
        retryable: error.retryable,
        retry_after_ms: error.retry_after_ms,
    }
}

type Pieces = BoxStream<'static, io::Result<Vec<u8>>>;

/// The length to send and the pieces that make it up.
async fn open(name: &str, source: &UploadSource) -> BackendResult<(u64, Pieces)> {
    match source {
        UploadSource::Bytes(bytes) => Ok(in_memory(bytes.clone())),
        UploadSource::File(local) => open_file(&local.path)
            .await
            .map_err(|error| failure(&format!("couldn't read {name}: {error}"))),
    }
}

fn in_memory(bytes: Arc<Vec<u8>>) -> (u64, Pieces) {
    let length = bytes.len();
    let pieces = stream::iter(0..length.div_ceil(CHUNK)).map(move |index| {
        let start = index * CHUNK;
        Ok(bytes[start..(start + CHUNK).min(length)].to_vec())
    });
    (length as u64, pieces.boxed())
}

async fn open_file(path: &Path) -> io::Result<(u64, Pieces)> {
    let not_a_file = || io::Error::other("not a file");
    // Looked at first: opening a FIFO waits for someone to write to it.
    if !tokio::fs::metadata(path).await?.is_file() {
        return Err(not_a_file());
    }
    let mut file = tokio::fs::File::open(path).await?;
    let meta = file.metadata().await?;
    if !meta.is_file() {
        return Err(not_a_file());
    }
    if meta.len() > 0 {
        return Ok((meta.len(), read_exactly(file, meta.len()).boxed()));
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(UNSIZED_MAX + 1)
        .read_to_end(&mut bytes)
        .await?;
    if bytes.len() as u64 > UNSIZED_MAX {
        return Err(io::Error::other(
            "its size can't be told, and it is over 100 MB",
        ));
    }
    Ok(in_memory(Arc::new(bytes)))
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
