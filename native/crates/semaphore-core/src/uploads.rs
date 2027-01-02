//! Files sent with a message, as the web's `attachmentSend.ts` does: the message goes first with
//! `pendingAttachments` set to how many, then each file uploads against the message's id
//! (`MESSAGE_ATTACHMENT`) and is attached to it. The server answers each attach with
//! `updateMessage`, which settles the row like any edit.
//!
//! A failed upload stays on its row with the server's reason until it's retried or removed; removing
//! one releases its pending slot (an attach with no file). Core holds each file's bytes (or its
//! path, deleting a copy it was given) only until that file has been attached or removed.
//!
//! An upload or attach that got no answer at all also retries by itself once the network comes
//! back or changes, at most [`MAX_AUTO_RETRIES`] times. That can't attach a file twice: uploading
//! attaches nothing, and attaching the same file again changes nothing.

use crate::backend::{
    FileDownloadError, FileUpload, FileWriteError, FileWriter, UploadProgress, UploadSource,
};
use crate::client::{Core, Effect, State};
use crate::e2ee::words;
use crate::lifecycle::{ConnectionState, NetworkState};
use crate::model::{
    Conversation, ErrorView, MessageLink, OutgoingFile, OutgoingFileView, OutgoingState,
    OutgoingView, UploadView,
};
use crate::platform::CoreError;
use crate::resync::unavailable;
use semaphore_wire::enums::{ErrorCode, ResourceType};
use semaphore_wire::types as wire;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

/// Progress goes to the row at most this often, or every this many bytes, whichever comes first.
const PROGRESS_EVERY_MS: u64 = 100;
const PROGRESS_EVERY_FRACTION: u64 = 20;

/// How often a file that got no answer is tried again without being asked.
pub const MAX_AUTO_RETRIES: u8 = 3;

pub(crate) struct UploadFile {
    /// Stable while others are removed, so progress lands on the right one.
    id: u64,
    name: String,
    mime_type: String,
    source: UploadSource,
    /// Measured before the job was made.
    size: u64,
    sent: u64,
    failed: Option<ErrorView>,
    running: bool,
    /// Dropped when the file starts; dropping it stops the upload.
    cancel: Option<oneshot::Sender<()>>,
    /// True once the bytes are uploaded and the attach request is under way.
    attaching: bool,
    /// The server's id for the bytes, once they're up: a retry only attaches them. An unattached
    /// file is kept there, and attaching one twice changes nothing.
    uploaded: Option<uuid::Uuid>,
    /// `failed` is for want of any answer, so trying again by itself may help.
    unanswered: bool,
    auto_retries: u8,
    /// [`State::network_epoch`] when the last attempt began.
    attempt_network: u64,
}

impl UploadFile {
    /// Whether it will be tried again by itself.
    fn will_retry(&self) -> bool {
        self.failed.is_some() && self.unanswered && self.auto_retries < MAX_AUTO_RETRIES
    }
}

/// One message's files, keyed by its send's nonce.
pub(crate) struct UploadJob {
    pub conversation: Conversation,
    /// The channel or DM holding a thread's parent, noted at send time.
    thread_home: Option<Conversation>,
    pub client_id: String,
    /// Known once the send is acknowledged; uploads wait for it.
    pub message_id: Option<String>,
    files: Vec<UploadFile>,
    /// Upload ids removed before the message was acknowledged, released once it is.
    owed_releases: Vec<u64>,
    /// How many of this job's files have been attached to the message.
    attached: u32,
    /// Whether the message was sent with text: without it, the files are all there is.
    has_text: bool,
}

impl UploadJob {
    pub fn new(
        conversation: Conversation,
        thread_home: Option<Conversation>,
        client_id: String,
        files: Vec<(OutgoingFile, u64)>,
        has_text: bool,
        next: &mut u64,
    ) -> Self {
        let files = files
            .into_iter()
            .map(|(file, size)| {
                *next += 1;
                let source = UploadSource::new(file.body);
                UploadFile {
                    id: *next,
                    name: file.name,
                    mime_type: file.mime_type,
                    size,
                    source,
                    sent: 0,
                    failed: None,
                    running: false,
                    cancel: None,
                    attaching: false,
                    uploaded: None,
                    unanswered: false,
                    auto_retries: 0,
                    attempt_network: 0,
                }
            })
            .collect();
        Self {
            conversation,
            thread_home,
            client_id,
            message_id: None,
            files,
            owed_releases: Vec::new(),
            attached: 0,
            has_text,
        }
    }

    pub fn views(&self) -> Vec<UploadView> {
        self.files
            .iter()
            .map(|file| UploadView {
                id: file.id,
                name: file.name.clone(),
                size_bytes: file.size,
                sent_bytes: file.sent,
                failed: file.failed.clone(),
            })
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

/// Why [`Core::file_to`] didn't finish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileSaveError {
    /// The download itself failed.
    Download(CoreError),
    /// The writer stopped: the user cancelled, or writing failed.
    Write(FileWriteError),
}

impl State {
    /// Every upload in progress, by the client id of the row it belongs to, and by its message's
    /// id once known: a row read again from the server has no client id.
    pub(crate) fn upload_views(&self) -> HashMap<String, Vec<UploadView>> {
        self.uploads
            .values()
            .flat_map(|job| {
                let ids = [Some(&job.client_id), job.message_id.as_ref()];
                ids.into_iter()
                    .flatten()
                    .map(|id| (id.clone(), job.views()))
            })
            .collect()
    }

    /// Where a thread is: its parent's channel or DM, if core knows. None for anything else.
    pub(crate) fn thread_home(&self, conversation: &Conversation) -> Option<Conversation> {
        let Conversation::Thread { parent_message_id } = conversation else {
            return None;
        };
        let parent = self.find_message(parent_message_id);
        let channel = |id| Conversation::Channel { id };
        parent
            .and_then(|parent| {
                parent.channel_id.map(channel).or_else(|| {
                    parent
                        .direct_message_group_id
                        .map(|id| Conversation::DirectMessage { id })
                })
            })
            .or_else(|| {
                let id = self.reading.thread_channels.get(parent_message_id)?;
                Some(channel(id.clone()))
            })
    }

    pub(crate) fn outgoing_view(&self) -> OutgoingView {
        let pending = self.sends.values().filter(|send| send.failed.is_none());
        let mut files = Vec::new();
        for (nonce, job) in &self.uploads {
            let conversation = job.thread_home.as_ref().unwrap_or(&job.conversation);
            let community_id = match conversation {
                Conversation::Channel { id } => self.community_of_channel(id),
                _ => None,
            };
            let parent_message_id = match &job.conversation {
                Conversation::Thread { parent_message_id } => Some(parent_message_id.clone()),
                _ => None,
            };
            let send_failed = self.sends.get(nonce).and_then(|send| send.failed.as_ref());
            files.extend(job.files.iter().map(|file| {
                let state = match send_failed.or(file.failed.as_ref()) {
                    // With no network, one that will try again is only waiting for it.
                    Some(_)
                        if send_failed.is_none()
                            && file.will_retry()
                            && self.network == NetworkState::Unavailable =>
                    {
                        OutgoingState::Waiting
                    }
                    Some(error) => OutgoingState::Failed {
                        error: error.clone(),
                    },
                    None if !file.running => OutgoingState::Waiting,
                    None if file.attaching => OutgoingState::Attaching,
                    None => OutgoingState::Sending,
                };
                OutgoingFileView {
                    client_nonce: nonce.clone(),
                    upload_id: file.id,
                    link: MessageLink {
                        community_id: community_id.clone(),
                        conversation: conversation.clone(),
                        message_id: job.message_id.clone(),
                    },
                    parent_message_id: parent_message_id.clone(),
                    name: file.name.clone(),
                    size_bytes: file.size,
                    sent_bytes: file.sent,
                    state,
                }
            }));
        }
        files.sort_by_key(|file| file.upload_id);
        OutgoingView {
            pending_sends: pending.count() as u32,
            files,
        }
    }

    /// Tries again the files that got no answer on an earlier network than this one.
    pub(crate) fn retry_unanswered_uploads(&mut self) {
        if self.network != NetworkState::Available || self.connection == ConnectionState::Suspended
        {
            return;
        }
        let epoch = self.network_epoch;
        let mut due = Vec::new();
        for (nonce, job) in &mut self.uploads {
            for file in &mut job.files {
                if file.will_retry() && file.attempt_network < epoch {
                    file.failed = None;
                    file.auto_retries += 1;
                    due.push(nonce.clone());
                }
            }
        }
        due.dedup();
        self.retry_unanswered_clips();
        for nonce in due {
            self.touch_upload_row(&nonce);
            self.push_effect(Effect::Upload(nonce));
        }
    }

    /// [`Core::remove_upload`] within one change.
    fn drop_upload(&mut self, client_nonce: &str, upload_id: u64) {
        let (message_id, optimistic) = {
            let Some(job) = self.uploads.get_mut(client_nonce) else {
                return;
            };
            match job.files.iter().find(|file| file.id == upload_id) {
                Some(file) if !file.attaching => {}
                _ => return,
            }
            let before_ack = job.message_id.is_none();
            let optimistic = before_ack.then(|| (job.conversation.clone(), job.client_id.clone()));
            job.files.retain(|file| file.id != upload_id);
            if before_ack {
                job.owed_releases.push(upload_id);
                (None, optimistic)
            } else {
                (job.message_id.clone(), optimistic)
            }
        };
        let Some(message_id) = message_id else {
            // Before the ack the row is this client's own optimistic one: take the removed
            // file's slot off its count so it isn't read as someone else's upload. Once the
            // ack is in, the server's count is what the row shows.
            if let Some((conversation, client_id)) = optimistic
                && let Some(window) = self.windows.get_mut(&conversation)
            {
                window.edit(&client_id, |dto| {
                    dto.pending_attachments =
                        dto.pending_attachments.map(|count| (count - 1).max(0));
                });
            }
            self.touch_upload_row(client_nonce);
            return;
        };
        let (done, drop_empty) = {
            let Some(job) = self.uploads.get(client_nonce) else {
                return;
            };
            let done = job.is_empty() && job.owed_releases.is_empty();
            // Not loaded: what was sent is all there is to go by, and the server is asked
            // before anything is deleted.
            let empty = job.is_empty()
                && job.attached == 0
                && self
                    .find_message(&message_id)
                    .map_or(!job.has_text, |dto| is_bare(&dto));
            (done, empty)
        };
        self.touch_upload_row(client_nonce);
        if done {
            self.uploads.remove(client_nonce);
        }
        if drop_empty {
            self.push_effect(Effect::DropEmptyMessage {
                message_id,
                upload_id,
            });
        } else {
            self.push_effect(Effect::ReleaseSlot {
                message_id,
                upload_id,
            });
        }
    }

    /// Asks for the job's row to be drawn again.
    fn touch_upload_row(&mut self, nonce: &str) {
        let Some(job) = self.uploads.get(nonce) else {
            return;
        };
        let ids = [job.message_id.clone(), Some(job.client_id.clone())];
        if let Some(window) = self.windows.get_mut(&job.conversation) {
            for id in ids.into_iter().flatten() {
                if window.edit(&id, |_| {}) {
                    break;
                }
            }
        }
    }

    /// The send behind these uploads was acknowledged: release slots removed before the ack, then
    /// start the files that remain. A message whose every file was removed, and that has no text,
    /// is deleted instead of staying behind empty.
    pub(crate) fn uploads_may_start(&mut self, nonce: &str, message_id: &str) {
        let (mut owed, has_files, has_text) = {
            let Some(job) = self.uploads.get_mut(nonce) else {
                return;
            };
            if job.message_id.is_some() {
                return;
            }
            job.message_id = Some(message_id.to_owned());
            let owed = std::mem::take(&mut job.owed_releases);
            (owed, !job.is_empty(), job.has_text)
        };
        // A resync may have loaded the message already (a send whose ack was lost, retried): what
        // it holds now beats what was drafted.
        let bare = self
            .find_message(message_id)
            .map_or(!has_text, |dto| is_bare(&dto));
        // The delete stands in for the last release: if it fails, it releases that slot itself.
        let drop_empty = if has_files || !bare { None } else { owed.pop() };
        for upload_id in owed {
            self.push_effect(Effect::ReleaseSlot {
                message_id: message_id.to_owned(),
                upload_id,
            });
        }
        if let Some(upload_id) = drop_empty {
            self.push_effect(Effect::DropEmptyMessage {
                message_id: message_id.to_owned(),
                upload_id,
            });
        }
        if has_files {
            self.push_effect(Effect::Upload(nonce.to_owned()));
        } else {
            self.uploads.remove(nonce);
        }
    }
}

/// Nothing left to keep the message for: no text, files or replies. One already removed isn't ours
/// to delete.
fn is_bare(dto: &wire::MessageDto) -> bool {
    // An encrypted message's text is not in its spans.
    dto.sealed.is_none()
        && dto.deleted_at.is_none()
        && dto.attachments.is_empty()
        && dto.reply_count <= 0
        && !has_text(dto)
}

pub(crate) fn has_text(dto: &wire::MessageDto) -> bool {
    let spans: Vec<_> = dto.spans.iter().map(crate::store::span_input).collect();
    crate::text::message_text_length(&spans) > 0
}

/// Why a file didn't arrive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFailure {
    pub error: CoreError,
    /// The server said no (403): asking again gets the same answer.
    pub refused: bool,
    /// A 404: usually for good, but the server can also answer it for a passing fault.
    pub missing: bool,
    /// How long the server asked to be left alone.
    pub retry_after_ms: Option<u64>,
}

/// Whether the server refused a file or has none, and how long it asked for.
fn file_refusal(error: &crate::backend::BackendError) -> (bool, bool, Option<u64>) {
    (
        error.status == 403,
        error.status == 404,
        error.retry_after_ms,
    )
}

/// No answer came at all, so the same request may well work on a better network.
fn unanswered(error: &crate::backend::BackendError) -> bool {
    error.status == 0 && error.retryable
}

fn failed(error: &crate::backend::BackendError) -> ErrorView {
    let mut view = error.view();
    if error.status == 413 && view.message.is_empty() {
        view.message = "The file is too large for this server".into();
    }
    view
}

impl Core {
    /// Uploads the job's waiting files one at a time, attaching each as it lands.
    pub(crate) async fn run_uploads(&self, nonce: String) {
        let Some(services) = self.services().cloned() else {
            return;
        };
        loop {
            let next = self.write(|state, _| {
                let network = state.network_epoch;
                let job = state.uploads.get_mut(&nonce)?;
                let message_id = job.message_id.clone()?;
                let home = job
                    .thread_home
                    .as_ref()
                    .unwrap_or(&job.conversation)
                    .clone();
                if job.files.iter().any(|file| file.running) {
                    return None;
                }
                let file = job.files.iter_mut().find(|file| file.failed.is_none())?;
                let (cancel, cancelled) = oneshot::channel();
                file.running = true;
                file.attempt_network = network;
                // Bytes already up aren't sent again, and can't be called back.
                file.attaching = file.uploaded.is_some();
                if file.uploaded.is_none() {
                    file.sent = 0;
                    file.cancel = Some(cancel);
                }
                Some((
                    home,
                    message_id.clone(),
                    file.id,
                    file.size,
                    FileUpload {
                        filename: file.name.clone(),
                        mime_type: file.mime_type.clone(),
                        source: file.source.clone(),
                        resource_type: ResourceType::MessageAttachment,
                        resource_id: Some(message_id.clone()),
                    },
                    cancelled,
                    file.uploaded,
                ))
            });
            let Some((home, message_id, file_id, total, upload, cancelled, uploaded)) = next else {
                return;
            };
            let file = match uploaded {
                Some(file) => file,
                None => {
                    if let Err(refused) = self.allow_file(&home).await {
                        self.refuse_file(&nonce, file_id, refused);
                        continue;
                    }
                    let progress = self.progress(nonce.clone(), file_id, total);
                    let uploaded = tokio::select! {
                        biased;
                        _ = cancelled => continue,
                        result = services
                            .backend
                            .file_upload_controller_upload_file(upload, progress) => result,
                    };
                    let named = uploaded
                        .map_err(|error| (failed(&error), unanswered(&error)))
                        .and_then(|file| {
                            uuid::Uuid::parse_str(&file.id).map_err(|_| {
                                let error = ErrorView {
                                    code: "FAILED".into(),
                                    message: format!(
                                        "the server named the upload oddly: {}",
                                        file.id
                                    ),
                                    retryable: false,
                                    retry_after_ms: None,
                                };
                                (error, false)
                            })
                        });
                    let attaching = self.write(|state, _| {
                        let job = state.uploads.get_mut(&nonce)?;
                        let file = job.files.iter_mut().find(|file| file.id == file_id)?;
                        file.cancel = None;
                        match named {
                            Ok(id) => {
                                file.uploaded = Some(id);
                                file.attaching = true;
                                Some(id)
                            }
                            Err((error, no_answer)) => {
                                file.running = false;
                                file.failed = Some(error);
                                file.unanswered = no_answer;
                                state.touch_upload_row(&nonce);
                                // The network may be back already: Wi-Fi gave way to mobile.
                                state.retry_unanswered_uploads();
                                None
                            }
                        }
                    });
                    let Some(id) = attaching else {
                        continue;
                    };
                    id
                }
            };
            if let Err(refused) = self.allow_file(&home).await {
                self.refuse_file(&nonce, file_id, refused);
                continue;
            }
            let attached = services
                .backend
                .messages_controller_add_attachment(
                    message_id,
                    wire::AddAttachmentDto {
                        file_id: Some(file),
                    },
                )
                .await
                .map(|_| ())
                // `FileNotOwned` is the one refusal that says the bytes are gone, or never were
                // this user's.
                .map_err(|error| {
                    let gone = error.code == ErrorCode::FileNotOwned;
                    (failed(&error), gone, unanswered(&error))
                });
            self.write(|state, _| {
                if let Some(job) = state.uploads.get_mut(&nonce) {
                    match attached {
                        // Its bytes go with it.
                        Ok(()) => {
                            if job.files.iter().any(|file| file.id == file_id) {
                                job.attached += 1;
                                job.files.retain(|file| file.id != file_id);
                            }
                        }
                        Err((error, gone, no_answer)) => {
                            if let Some(file) = job.files.iter_mut().find(|file| file.id == file_id)
                            {
                                file.running = false;
                                file.attaching = false;
                                file.failed = Some(error);
                                file.unanswered = no_answer;
                                if gone {
                                    file.uploaded = None;
                                    file.sent = 0;
                                }
                            }
                        }
                    }
                    let done = job.is_empty() && job.owed_releases.is_empty();
                    state.touch_upload_row(&nonce);
                    if done {
                        state.uploads.remove(&nonce);
                    }
                    state.retry_unanswered_uploads();
                }
            });
        }
    }

    /// Whether a file may go into `home` now.
    async fn allow_file(&self, home: &Conversation) -> Result<(), CoreError> {
        self.guard_conversation(home, words::FILE_CHAT_ENCRYPTED)
            .await
    }

    /// The file stays on its row with why it did not go.
    fn refuse_file(&self, nonce: &str, file_id: u64, refused: CoreError) {
        let message = match refused {
            CoreError::Failed { message } => message,
            _ => words::COULD_NOT_SEND.to_owned(),
        };
        self.write(|state, _| {
            let Some(job) = state.uploads.get_mut(nonce) else {
                return;
            };
            if let Some(file) = job.files.iter_mut().find(|file| file.id == file_id) {
                file.running = false;
                file.attaching = false;
                file.cancel = None;
                file.unanswered = false;
                file.failed = Some(ErrorView {
                    code: "E2EE_NOT_SENT".into(),
                    message,
                    retryable: true,
                    retry_after_ms: None,
                });
            }
            state.touch_upload_row(nonce);
        });
    }

    /// Reports an upload's progress to its row, now and then.
    fn progress(&self, nonce: String, file_id: u64, total: u64) -> UploadProgress {
        let core = self.clone();
        let last = Mutex::new((0u64, 0u64));
        Arc::new(move |sent: u64| {
            let now = core.now_ms();
            {
                let mut last = last.lock().unwrap_or_else(|p| p.into_inner());
                let step = (total / PROGRESS_EVERY_FRACTION).max(1);
                // Less than last time is a file starting over, which the row hears at once.
                let onward = sent >= last.0 && sent < last.0 + step;
                if sent < total && onward && now < last.1 + PROGRESS_EVERY_MS {
                    return;
                }
                *last = (sent, now);
            }
            core.write(|state, _| {
                let touched = state
                    .uploads
                    .get_mut(&nonce)
                    .and_then(|job| job.files.iter_mut().find(|file| file.id == file_id))
                    .is_some_and(|file| {
                        file.sent = sent.min(total);
                        true
                    });
                if touched {
                    state.touch_upload_row(&nonce);
                }
            });
        })
    }

    /// Tries a failed upload again. `upload_id` is its [`UploadView::id`], stable as the others come
    /// and go.
    pub async fn retry_upload(
        &self,
        client_nonce: String,
        upload_id: u64,
    ) -> Result<(), CoreError> {
        self.services().ok_or_else(|| unavailable("uploading"))?;
        self.write(|state, _| {
            let Some(job) = state.uploads.get_mut(&client_nonce) else {
                return;
            };
            if let Some(file) = job.files.iter_mut().find(|file| file.id == upload_id) {
                file.failed = None;
                // Asked for: the next drop may try again by itself.
                file.auto_retries = 0;
            }
            state.touch_upload_row(&client_nonce);
            if state
                .uploads
                .get(&client_nonce)
                .is_some_and(|job| job.message_id.is_some())
            {
                state.push_effect(Effect::Upload(client_nonce.clone()));
            }
        });
        Ok(())
    }

    /// Gives up on an upload in any state but attaching: its bytes are dropped and, once the
    /// message exists, its slot is released; an emptied message with no text, attached files or
    /// replies is deleted (one that isn't loaded is read from the server first).
    pub async fn remove_upload(
        &self,
        client_nonce: String,
        upload_id: u64,
    ) -> Result<(), CoreError> {
        self.write(|state, _| state.drop_upload(&client_nonce, upload_id));
        Ok(())
    }

    /// [`Self::remove_upload`] for each of `upload_ids` ([`OutgoingFileView::upload_id`]), in one
    /// change, so that none of them starts while the others go. Other files are left alone.
    pub async fn cancel_uploads(&self, upload_ids: Vec<u64>) -> Result<(), CoreError> {
        self.write(|state, _| {
            for file in state.outgoing_view().files {
                if upload_ids.contains(&file.upload_id) {
                    state.drop_upload(&file.client_nonce, file.upload_id);
                }
            }
        });
        Ok(())
    }

    /// Unfinished sends and uploads, in every conversation.
    pub fn outgoing(&self) -> OutgoingView {
        self.read(|state| state.outgoing_view())
    }

    /// Deletes a message left empty by removing its last file. Asks the server first: the loaded
    /// copy can miss an edit, a file or replies (the socket was down), and the delete takes the
    /// replies too. If the message isn't empty, or the read or the delete fails, releases the slot
    /// instead, so the server doesn't wait for a file that will never come.
    pub(crate) async fn drop_empty_message(&self, message_id: String) {
        let Some(services) = self.services() else {
            return;
        };
        let session = self.read(|state| state.session_epoch);
        let empty = match services
            .backend
            .messages_controller_find_one(message_id.clone())
            .await
        {
            Ok(dto) => {
                self.write(|state, _| {
                    if state.session_epoch == session {
                        state.take_sealed(&dto);
                    }
                });
                Some(dto).filter(is_bare)
            }
            Err(error) => {
                log::warn!("reading a message before deleting it failed: {error}");
                None
            }
        };
        // Signed out meanwhile: the delete, or the release, would be someone else's.
        if self.read(|state| state.session_epoch) != session {
            return;
        }
        if let Some(dto) = empty {
            // The server's copy will do: the conversation may not be loaded here.
            match self.delete_own_message(&dto, session).await {
                Ok(_) => return,
                Err(error) => log::warn!("deleting an empty message failed: {error}"),
            }
            if self.read(|state| state.session_epoch) != session {
                return;
            }
        }
        self.release_slot(message_id).await;
    }

    pub(crate) async fn release_slot(&self, message_id: String) {
        let Some(services) = self.services() else {
            return;
        };
        if let Err(error) = services
            .backend
            .messages_controller_add_attachment(
                message_id,
                wire::AddAttachmentDto { file_id: None },
            )
            .await
        {
            log::warn!("releasing an upload's slot failed: {error}");
        }
    }

    /// A file's bytes, with the session's auth: an attachment, its thumbnail, an avatar or an
    /// emoji. Nothing is kept here; the caller caches.
    pub async fn file(&self, file_id: String, thumbnail: bool) -> Result<Vec<u8>, CoreError> {
        self.file_or_failure(file_id, thumbnail)
            .await
            .map_err(|failure| failure.error)
    }

    /// [`Self::file`], saying of a failure whether asking again could help.
    pub async fn file_or_failure(
        &self,
        file_id: String,
        thumbnail: bool,
    ) -> Result<Vec<u8>, FileFailure> {
        let services = self.services().ok_or_else(|| FileFailure {
            error: unavailable("files"),
            refused: false,
            missing: false,
            retry_after_ms: None,
        })?;
        let fetched = if thumbnail {
            services
                .backend
                .file_controller_get_file_thumbnail(file_id)
                .await
        } else {
            services.backend.file_controller_get_file(file_id).await
        };
        fetched.map_err(|error| {
            let (refused, missing, retry_after_ms) = file_refusal(&error);
            FileFailure {
                error: self.backend_failed(error),
                refused,
                missing,
                retry_after_ms,
            }
        })
    }

    /// Streams a file's bytes into `writer` with the session's auth, resuming with `Range` after a
    /// break: for saving a download without holding it in memory. The length is checked at the end.
    pub async fn file_to(
        &self,
        file_id: String,
        writer: Arc<dyn FileWriter>,
    ) -> Result<(), FileSaveError> {
        let services = self
            .services()
            .ok_or_else(|| FileSaveError::Download(unavailable("files")))?;
        services
            .backend
            .file_controller_stream_file(file_id, writer)
            .await
            .map_err(|error| match error {
                FileDownloadError::Backend(error) => {
                    FileSaveError::Download(self.backend_failed(error))
                }
                FileDownloadError::Write(reason) => FileSaveError::Write(reason),
            })
    }

    /// Bytes `start..=end` of a file, with the session's auth, for a client writing it out as it
    /// arrives: the whole size comes back once the server says it.
    ///
    /// A server that ignores `Range` for more than a small file is `CoreError::Refused` with the
    /// code `CLIENT_NO_RANGE`, its message fit to show.
    pub async fn file_range(
        &self,
        file_id: String,
        start: u64,
        end: u64,
    ) -> Result<crate::model::FileRange, CoreError> {
        let services = self.services().ok_or_else(|| unavailable("files"))?;
        services
            .backend
            .file_controller_get_file_range(file_id, start, end)
            .await
            .map_err(|error| {
                if error.code.as_str() == crate::backend::client_codes::CLIENT_NO_RANGE {
                    return CoreError::Refused {
                        code: error.code.as_str().into_owned(),
                        message: error.message,
                    };
                }
                self.backend_failed(error)
            })
    }
}

#[cfg(test)]
mod file_tests {
    use super::*;

    #[test]
    fn only_a_refusal_is_final() {
        let error = |status| crate::backend::BackendError {
            status,
            code: semaphore_wire::enums::ErrorCode::Unknown("UNKNOWN".into()),
            message: String::new(),
            retryable: false,
            retry_after_ms: Some(7),
        };
        assert_eq!(file_refusal(&error(403)), (true, false, Some(7)));
        // Not for good at once: the server can answer it for a passing fault.
        assert_eq!(file_refusal(&error(404)), (false, true, Some(7)));
        for status in [0, 401, 408, 429, 500, 502, 503] {
            assert_eq!(
                file_refusal(&error(status)),
                (false, false, Some(7)),
                "{status}"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sealed_message_is_never_removed_as_empty() {
        let mut dto: wire::MessageDto = serde_json::from_value(serde_json::json!({
            "id": "m", "authorId": "me", "channelId": null, "directMessageGroupId": "chat",
            "sentAt": "2026-09-22T18:00:00.000Z", "spans": [], "attachments": [],
            "reactions": [], "replyCount": 0, "pinned": false,
        }))
        .unwrap();
        assert!(is_bare(&dto));
        dto.sealed = Some("AAAA".into());
        assert!(!is_bare(&dto));
    }
}
