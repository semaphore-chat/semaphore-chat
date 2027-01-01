/**
 * Sending a message with attachments: optimistic row, background uploads
 * with progress, and per-file retry / remove / cancel.
 *
 * Server flow (unchanged): the message is created first over the socket
 * with `pendingAttachments: N` and no attachments. Each file is then
 * uploaded (POST /file-upload, resourceId = the message id) and attached
 * (POST /messages/:id/attachments { fileId }), which releases one pending
 * slot and broadcasts UPDATE_MESSAGE. Attaching without a fileId releases a
 * slot without a file: that's what Remove and Cancel send, and a message
 * left with no text and no files is deleted (DELETE /messages/:id).
 *
 * Client flow:
 * 1. `sendMessageWithAttachments` inserts the optimistic 'pending' row (same
 *    clientId reconciliation as a text message, see utils/optimisticSend.ts)
 *    and registers each file in utils/pendingUploadStore.ts as 'waiting'.
 * 2. When the send is acked, every file uploads in parallel ('uploading'
 *    with progress), then attaches ('attaching'); attaches run one at a time
 *    per message so the server's position counter never races. Each attach
 *    writes the updated message into the cache (the row keeps its clientId,
 *    so it never remounts) and the file turns 'done': the tile disappears
 *    and the real attachment renders in its place.
 * 3. A failed upload or attach turns the file 'failed' (toast + inline
 *    error): Retry re-uploads it (or only re-attaches an uploaded file),
 *    Remove releases its slot. A failed SEND leaves the row 'failed' with
 *    the usual Retry/Delete (OptimisticMessageActions); its files wait.
 *
 * Runs are module-level, not tied to a component: leaving the conversation
 * doesn't stop them, and the row finds its entry again on return. A page
 * reload loses them: the message stays with the files that made it, and the
 * server keeps counting the missing ones as pending. So while files are
 * uploading the page asks before it is left (in a browser) and the web update
 * waits, and signing out releases the slots first (`releaseAllAttachmentSends`).
 *
 * In an encrypted DM the order is reversed: each file is encrypted and uploaded
 * first (e2ee/chat/fileUpload.ts), then one sealed message names them all. No
 * message is on the server until then, so there are no slots to release. A
 * message that was to go encrypted never takes the readable path: a chat found
 * encrypted after a readable send switches to this one, and files of a readable
 * message that is already stored go into a new sealed message. An unsent
 * message lives here, not only in the list: a list that is loaded again gets its
 * row back.
 */
import { ErrorCode } from "@semaphore-chat/shared";
import { describeSendFailure, isDeletedWhileSending, newSendIdentity, SendFailedError } from "./sendAck";
import type { QueryClient } from "@tanstack/react-query";
import {
  messagesControllerAddAttachment,
  messagesControllerRemove,
} from "../api-client/sdk.gen";
import { EMPTY_MESSAGE_FIELDS, type Message } from "../types/message.type";
import type { MessageContext, NewMessagePayload, SendMessageResult } from "../hooks/useSendMessage";
import {
  findMessageInInfinite,
  isDetachedFromLiveEdge,
  markOptimisticPending,
  OPTIMISTIC_ID_PREFIX,
  prependMessageToInfinite,
  removeOptimisticMessage,
} from "./messageCacheUpdaters";
import {
  findSavedByNonce,
  inFlightClientIds,
  messagesQueryKeyFor,
  reconcileAfterSend,
  type MessagesInfiniteData,
} from "./optimisticSend";
import {
  createPreviewUrl,
  clearPendingUploads,
  deletePendingUpload,
  getPendingUpload,
  removePendingFile,
  listPendingUploads,
  setPendingUpload,
  subscribePendingUploads,
  updatePendingFile,
  updatePendingUpload,
  type PendingFile,
} from "./pendingUploadStore";
import { UploadAbortedError, UploadHttpError, uploadFileWithProgress } from "./uploadFileWithProgress";
import { setUpdateUploading } from "./swUpdate";
import { getHttpStatus } from "./httpError";
import { applyToMessage, replacedBy } from "../socket-hub/messageSync";
import {
  canSeal,
  COULD_NOT_SEND,
  DmNotSentError,
  forgetDmSend,
  guardDm,
  noteDmSend,
  sealingNow,
  watchSealing,
} from "../data/chat/dmSend";
import { FILE_CHAT_ENCRYPTED, FILE_UNREADABLE } from "../data/chat/encryptionWords";
import { bindFiles, FileReadError, isBound, uploadSealed } from "../e2ee/chat/fileUpload";
import { keepSent, sealedFileId } from "../e2ee/chat/files";
import { VoiceSessionType } from "../contexts/VoiceContext";
import { logger } from "./logger";
import { recordSlowmodeSavedSend } from "../data/slowmode";

/** What a run needs from the app, captured when the message is sent. */
export interface AttachmentSendRuntime {
  queryClient: QueryClient;
  contextType: MessageContext;
  contextId: string;
  /** Shows an error to the user (the app's toast, which screen readers announce). */
  notifyError?: (message: string) => void;
  /**
   * Primes the authenticated-file cache with the local copy of a file that
   * just got attached, so the real attachment renders at once instead of
   * downloading what was just uploaded (see FileCacheProvider).
   */
  seedFileBlob?: (fileId: string, file: File) => void;
}

const runtimes = new Map<string, AttachmentSendRuntime>();
const abortControllers = new Map<string, AbortController>();
const attachQueues = new Map<string, Promise<void>>();

/** The sends the server has not answered yet, each with the message id it will give (null: not sent). */
const sending = new Map<string, Promise<string | null>>();
/** Signing out: these take the message id when it comes, and upload nothing. */
const releasing = new Set<string>();

/** What it takes to send a message of a list (again): kept while its files are. */
interface Outgoing {
  payload: NewMessagePayload;
  send: (payload: NewMessagePayload) => Promise<SendMessageResult>;
  /** Its row. Not in the list where that was detached from the live edge. */
  optimistic: Message;
  /** Of an encrypted send: its row shows as unsent and waits for Retry. */
  held: boolean;
  /** What made it unsent: a row that is put back shows it again. */
  failure?: SendMessageResult;
  posting: boolean;
  /** The files were uploaded anew once, after the server no longer had them. */
  redone: boolean;
}
const outgoing = new Map<string, Outgoing>();
/** Counts sign-outs: what waits across one is dropped. */
let session = 0;

/** Whether leaving now would lose a file that is on its way up. */
function isUploading(): boolean {
  return listPendingUploads().some((entry) =>
    entry.files.some(
      (file) =>
        file.status === "encrypting" ||
        file.status === "uploading" ||
        file.status === "attaching" ||
        (file.status === "waiting" && sending.has(entry.clientId)),
    ),
  );
}

function warnBeforeLeaving(event: BeforeUnloadEvent): void {
  event.preventDefault();
  // Older browsers ask only when this is set.
  event.returnValue = true;
}

let guarded = false;

/** The leave warning and the held web update, only while something is uploading. */
function guardUploads(): void {
  const uploading = isUploading();
  if (uploading === guarded) return;
  guarded = uploading;
  if (uploading) window.addEventListener("beforeunload", warnBeforeLeaving);
  else window.removeEventListener("beforeunload", warnBeforeLeaving);
  setUpdateUploading(uploading);
}

subscribePendingUploads(guardUploads);

/**
 * Runs the message's send (or resend), counting its files as on their way until the server has answered.
 * `messageIdOf` reads the message's id from the answer.
 */
export async function whileSending<T>(
  clientId: string,
  send: () => Promise<T>,
  messageIdOf: (result: T) => string | null | undefined,
): Promise<T> {
  const sent = send();
  sending.set(
    clientId,
    sent.then(
      (result) => messageIdOf(result) ?? null,
      () => null,
    ),
  );
  guardUploads();
  try {
    return await sent;
  } finally {
    sending.delete(clientId);
    guardUploads();
  }
}

const fileKey = (clientId: string, localId: string) => `${clientId}\u0000${localId}`;

function flattenText(spans: NewMessagePayload["spans"] | undefined): string {
  return (spans ?? []).map((s) => s.text ?? "").join("");
}

/** A short reason from an Error or a thrown API error body (`{ statusCode, message }`). */
export function describeError(error: unknown, fallback: string): string {
  if (error instanceof Error && error.message) return error.message;
  if (error && typeof error === "object" && "message" in error) {
    const { message } = error as { message?: unknown };
    if (typeof message === "string" && message) return message;
    if (Array.isArray(message) && typeof message[0] === "string") return message[0];
  }
  return fallback;
}

function findFile(clientId: string, localId: string): PendingFile | undefined {
  return getPendingUpload(clientId)?.files.find((f) => f.localId === localId);
}

/** Runs `task` after every earlier attach/release of this message. */
function enqueue(clientId: string, task: () => Promise<void>): Promise<void> {
  const previous = attachQueues.get(clientId) ?? Promise.resolve();
  const next = previous.then(task, task);
  attachQueues.set(clientId, next);
  void next.finally(() => {
    if (attachQueues.get(clientId) === next) attachQueues.delete(clientId);
  });
  return next;
}

function forget(clientId: string): void {
  const entry = getPendingUpload(clientId);
  const nonce = outgoing.get(clientId)?.payload.clientNonce;
  // What was noted as it was sent goes with it
  if (entry?.sealed && nonce) forgetDmSend(nonce);
  entry?.files.forEach((f) => abortControllers.get(fileKey(clientId, f.localId))?.abort());
  deletePendingUpload(clientId);
  runtimes.delete(clientId);
  outgoing.delete(clientId);
  releasing.delete(clientId);
}

/** Drops the entry once every file is attached (their tiles have been replaced by the real attachments). */
function finishIfComplete(clientId: string): void {
  const entry = getPendingUpload(clientId);
  if (entry && entry.files.every((f) => f.status === "done")) forget(clientId);
}

function fail(clientId: string, localId: string, error: unknown): void {
  const file = findFile(clientId, localId);
  if (!file) return;
  const unreadable = error instanceof FileReadError;
  const message = unreadable ? FILE_UNREADABLE : describeError(error, "Upload failed");
  const errorKind = unreadable ? "gone" : message === FILE_CHAT_ENCRYPTED ? "plain" : undefined;
  updatePendingFile(clientId, localId, { status: "failed", error: message, errorKind });
  runtimes.get(clientId)?.notifyError?.(
    errorKind ? message : `Couldn't upload ${file.name}: ${message}`,
  );
}

/** The message as the server has it now, into every cache that holds it (a thread reply is in no list). */
function writeMessage(clientId: string, message: Message): void {
  const runtime = runtimes.get(clientId);
  if (runtime) void applyToMessage(runtime.queryClient, message, replacedBy(message));
}

/** Throws, or resolves, before a file of a DM goes out; nothing to wait for elsewhere. */
function guardUpload(clientId: string): Promise<void> | void {
  const runtime = runtimes.get(clientId);
  if (runtime?.contextType === VoiceSessionType.Dm) return guardDm(runtime.contextId);
}

async function attach(clientId: string, localId: string): Promise<void> {
  await enqueue(clientId, async () => {
    const entry = getPendingUpload(clientId);
    const file = findFile(clientId, localId);
    if (!entry?.messageId || !file?.fileId || file.status !== "attaching") return;
    try {
      const held = guardUpload(clientId);
      if (held) await held;
      const { data } = await messagesControllerAddAttachment({
        path: { id: entry.messageId },
        body: { fileId: file.fileId },
        throwOnError: true,
      });
      runtimes.get(clientId)?.seedFileBlob?.(file.fileId, file.file);
      writeMessage(clientId, data);
      updatePendingFile(clientId, localId, { status: "done", progress: 1, error: null });
      finishIfComplete(clientId);
    } catch (error) {
      // The message is gone (deleted meanwhile): nothing left to attach to.
      if (getHttpStatus(error) === 404) {
        forget(clientId);
        return;
      }
      // The server released the upload (it waited a week): a retry has to upload it again
      if ((error as { errorCode?: unknown } | null)?.errorCode === ErrorCode.FILE_NOT_OWNED) {
        updatePendingFile(clientId, localId, { fileId: null });
      }
      fail(clientId, localId, error);
    }
  });
}

async function upload(clientId: string, localId: string): Promise<void> {
  const entry = getPendingUpload(clientId);
  const file = findFile(clientId, localId);
  if (!entry?.messageId || !file) return;
  // Picked for an encrypted chat: it goes nowhere readable
  if (isBound(file.file)) return fail(clientId, localId, new Error(FILE_CHAT_ENCRYPTED));
  const controller = new AbortController();
  const key = fileKey(clientId, localId);
  abortControllers.set(key, controller);
  updatePendingFile(clientId, localId, { status: "uploading", progress: 0, error: null });
  let fileId: string;
  const runtime = runtimes.get(clientId);
  const chat = runtime && dmOf(runtime);
  let turned = false;
  let unwatch: (() => void) | undefined;
  try {
    // Readable files go into no chat that is, or may be, encrypted
    const held = guardUpload(clientId);
    if (held) await held;
    // Nor does the rest of one that is on its way as the chat turns on
    if (chat) {
      unwatch = watchSealing(chat, () => {
        turned = true;
        controller.abort();
      });
    }
    const uploaded = await uploadFileWithProgress(file.file, {
      resourceType: "MESSAGE_ATTACHMENT",
      resourceId: entry.messageId,
      signal: controller.signal,
      // Whole percents: no re-render per progress event of a fast upload.
      onProgress: (fraction) =>
        updatePendingFile(clientId, localId, { progress: Math.floor(fraction * 100) / 100 }),
    });
    fileId = uploaded.id;
  } catch (error) {
    if (turned) return fail(clientId, localId, new Error(FILE_CHAT_ENCRYPTED));
    // Cancelled: removeAttachment() already dropped the file.
    if (error instanceof UploadAbortedError) return;
    // The server takes no file for this message: it was deleted meanwhile, and a retry could never work.
    if (error instanceof UploadHttpError && error.errorCode === ErrorCode.UPLOAD_TARGET_NOT_ALLOWED) forget(clientId);
    else fail(clientId, localId, error);
    return;
  } finally {
    unwatch?.();
    if (abortControllers.get(key) === controller) abortControllers.delete(key);
  }
  updatePendingFile(clientId, localId, { status: "attaching", progress: 1, fileId });
  await attach(clientId, localId);
}

/** Registers the files of a message about to be sent (all 'waiting'). */
function register(
  runtime: AttachmentSendRuntime,
  clientId: string,
  files: File[],
  hasText: boolean,
  sealed = false,
): void {
  runtimes.set(clientId, runtime);
  setPendingUpload({
    clientId,
    messageId: null,
    hasText,
    ...(sealed ? { sealed } : {}),
    files: files.map((file, i) => ({
      localId: `f${i}`,
      file,
      name: file.name,
      size: file.size,
      mimeType: file.type || "application/octet-stream",
      previewUrl: createPreviewUrl(file),
      status: "waiting",
      progress: 0,
      fileId: null,
      error: null,
    })),
  });
}

const dmOf = (runtime: AttachmentSendRuntime): string | null =>
  runtime.contextType === VoiceSessionType.Dm ? runtime.contextId : null;

/** Whether these files of this DM have to go encrypted. */
function goesSealed(runtime: AttachmentSendRuntime, files: readonly File[]): boolean {
  const chat = dmOf(runtime);
  return chat !== null && (files.some(isBound) || sealingNow(chat) !== null);
}

/** A readable send refused because the chat is encrypted, or is being turned so. */
function foundEncrypted(error: unknown): boolean {
  const refused = error as { blocked?: { why?: string }; errorCode?: string } | undefined;
  const why = refused?.blocked?.why;
  return why === "files" || why === "turning_on" || refused?.errorCode === ErrorCode.CHAT_ENCRYPTED;
}

/** From here on this send is an encrypted one: same row, same nonce, the files from their originals. */
function seal(clientId: string): void {
  bindFiles(getPendingUpload(clientId)?.files.map((f) => f.file) ?? []);
  updatePendingUpload(clientId, (entry) => (entry.sealed ? entry : { ...entry, sealed: true }));
}

/** What the server has is a readable message after all (an answer that was lost): its files go as for any. */
function unseal(clientId: string): void {
  const entry = getPendingUpload(clientId);
  if (!entry?.sealed) return;
  // Encrypted uploads under way are of no use to it
  entry.files.forEach((f) => abortControllers.get(fileKey(clientId, f.localId))?.abort());
  entry.files.forEach((f) => abortControllers.delete(fileKey(clientId, f.localId)));
  updatePendingUpload(clientId, (entry) => ({
    ...entry,
    sealed: false,
    files: entry.files.map((f) => ({ ...f, status: "waiting", progress: 0, fileId: null, sealed: undefined })),
  }));
}

async function uploadEncrypted(clientId: string, localId: string): Promise<void> {
  const file = findFile(clientId, localId);
  const key = fileKey(clientId, localId);
  if (!file || abortControllers.has(key)) return;
  const controller = new AbortController();
  abortControllers.set(key, controller);
  updatePendingFile(clientId, localId, {
    status: "waiting",
    progress: 0,
    fileId: null,
    sealed: undefined,
    error: null,
    errorKind: undefined,
  });
  try {
    const made = await uploadSealed(file.file, {
      signal: controller.signal,
      onState: (status) => updatePendingFile(clientId, localId, { status, progress: 0 }),
      onProgress: (fraction) =>
        updatePendingFile(clientId, localId, { progress: Math.floor(fraction * 100) / 100 }),
    });
    if (controller.signal.aborted) return;
    updatePendingFile(clientId, localId, { status: "ready", progress: 1, fileId: made.ref.id, sealed: made });
  } catch (error) {
    if (error instanceof UploadAbortedError || controller.signal.aborted) return;
    fail(clientId, localId, error);
  } finally {
    if (abortControllers.get(key) === controller) abortControllers.delete(key);
  }
}

async function uploadAllEncrypted(clientId: string): Promise<void> {
  const files = getPendingUpload(clientId)?.files ?? [];
  await Promise.all(
    files
      .filter((f) => f.status === "waiting" || f.status === "failed")
      .map((f) => uploadEncrypted(clientId, f.localId)),
  );
}

const ALL_SENT: SendMessageResult = { success: true };

/** The row of an encrypted send becomes unsent, with Retry. Where no list shows it, a notice says so. */
function hold(clientId: string, result: SendMessageResult): void {
  const run = outgoing.get(clientId);
  const runtime = runtimes.get(clientId);
  if (!run || !runtime) return;
  run.held = true;
  run.failure = result;
  const queryKey = messagesQueryKeyFor(runtime.contextType, runtime.contextId);
  reconcileAfterSend(runtime.queryClient, queryKey, clientId, run.optimistic, result);
  const list = runtime.queryClient.getQueryData<MessagesInfiniteData>(queryKey);
  if (!findMessageInInfinite(list, clientId)) runtime.notifyError?.(describeSendFailure(result.error));
}

/** A list that was just read has no row of an unsent message: puts it back, or finds the message the server has. */
function putBack(clientId: string, run: Outgoing, runtime: AttachmentSendRuntime): void {
  const queryKey = messagesQueryKeyFor(runtime.contextType, runtime.contextId);
  const list = runtime.queryClient.getQueryData<MessagesInfiniteData>(queryKey);
  if (!list || isDetachedFromLiveEdge(list) || findMessageInInfinite(list, clientId)) return;
  const saved = findSavedByNonce(list, run.payload.clientNonce!);
  if (saved) return startAttachmentUploads(clientId, saved.id, !!saved.sealed || !!saved.sealedState);
  runtime.queryClient.setQueryData<MessagesInfiniteData>(queryKey, (old) =>
    prependMessageToInfinite(old, run.optimistic),
  );
  if (run.failure) reconcileAfterSend(runtime.queryClient, queryKey, clientId, run.optimistic, run.failure);
}

const watched = new WeakSet<QueryClient>();

/** Puts the rows of unsent encrypted messages back into lists that are read again. */
function watchLists(queryClient: QueryClient): void {
  if (watched.has(queryClient)) return;
  watched.add(queryClient);
  const cache = queryClient.getQueryCache();
  cache.subscribe((event) => {
    // Only reads from the server: what this app writes itself is as it wants it
    if (event.type !== "updated" || event.action.type !== "success" || event.action.manual) return;
    for (const [clientId, run] of outgoing) {
      const runtime = runtimes.get(clientId);
      if (runtime?.queryClient !== queryClient || !getPendingUpload(clientId)?.sealed) continue;
      const queryKey = messagesQueryKeyFor(runtime.contextType, runtime.contextId);
      if (cache.find({ queryKey, exact: true }) === event.query) putBack(clientId, run, runtime);
    }
  });
}

/** Posts the sealed message once every file that is still in it is uploaded. Null: not yet, or not now. */
async function postEncrypted(clientId: string): Promise<SendMessageResult | null> {
  const entry = getPendingUpload(clientId);
  const run = outgoing.get(clientId);
  const runtime = runtimes.get(clientId);
  if (!entry?.sealed || !run || !runtime || run.held || run.posting) return null;
  if (entry.files.some((f) => f.status !== "ready")) return null;
  run.posting = true;
  const began = session;
  const sent = entry.files;
  const refs = sent.map((f) => f.sealed!.ref);
  for (const f of sent) updatePendingFile(clientId, f.localId, { status: "attaching" });
  inFlightClientIds.add(clientId);
  let result: SendMessageResult;
  try {
    result = await whileSending(
      clientId,
      () =>
        run.send({
          ...run.payload,
          attachments: [],
          pendingAttachments: 0,
          sentAt: new Date().toISOString(),
          files: refs,
        }),
      (answer) => answer.messageId,
    );
  } finally {
    inFlightClientIds.delete(clientId);
    run.posting = false;
  }
  if (session !== began) return result;
  const queryKey = messagesQueryKeyFor(runtime.contextType, runtime.contextId);
  const reconcile = () => reconcileAfterSend(runtime.queryClient, queryKey, clientId, run.optimistic, result);

  if (result.success && result.messageId && !result.message) {
    unseal(clientId);
    reconcile();
    startAttachmentUploads(clientId, result.messageId, false);
    return result;
  }
  if (result.success && result.messageId) {
    // My own copies into the cache, so that the row does not download them
    for (const [i, file] of sent.entries()) {
      const id = sealedFileId(result.messageId, refs[i].id);
      const thumb = file.sealed!.thumb;
      // Only a saved download: a file that can't be read by now is fetched like any other
      await Promise.all([keepSent(id, "file", file.file), thumb && keepSent(id, "thumb", thumb)]).catch(
        () => undefined,
      );
    }
    reconcile();
    forget(clientId);
    return result;
  }
  if (isDeletedWhileSending(result.error)) {
    reconcile();
    forget(clientId);
    return result;
  }
  // The message turned up meanwhile (`startAttachmentUploads`): there is nothing to hold
  if (!getPendingUpload(clientId)?.sealed) return result;
  // The server cleaned one of the uploads up meanwhile: all of them again, once by itself
  const gone = (result.error as { errorCode?: unknown } | undefined)?.errorCode === ErrorCode.FILE_NOT_OWNED;
  for (const f of sent) {
    updatePendingFile(clientId, f.localId, { status: gone ? "waiting" : "ready" });
  }
  if (gone && !run.redone) {
    run.redone = true;
    await uploadAllEncrypted(clientId);
    return postEncrypted(clientId);
  }
  hold(clientId, result);
  return result;
}

/**
 * The files of an encrypted message, then the message. Resolves at once, so that the composer is free while they
 * upload: how it ends shows on its row.
 */
async function sendEncrypted(clientId: string): Promise<SendMessageResult> {
  const run = outgoing.get(clientId);
  const runtime = runtimes.get(clientId);
  if (!run || !runtime) return ALL_SENT;
  seal(clientId);
  // Now, not when the files are up: a person who starts over in between has to be asked about
  noteDmSend(runtime.contextId, run.payload.clientNonce!);
  watchLists(runtime.queryClient);
  run.held = false;
  run.failure = undefined;
  // Nothing leaves before encryption is on; the row waits as a text does
  if (sealingNow(runtime.contextId) === "turning_on") {
    const result: SendMessageResult = { success: false, error: new DmNotSentError({ why: "turning_on" }) };
    hold(clientId, result);
    return result;
  }
  void (async () => {
    // Nothing is encrypted or uploaded where the message could not be sent
    if (!(await canSeal())) {
      return hold(clientId, { success: false, error: new SendFailedError("E2EE_NOT_SENT", COULD_NOT_SEND) });
    }
    await uploadAllEncrypted(clientId);
    await postEncrypted(clientId);
  })();
  return ALL_SENT;
}

/**
 * A retry of a readable send with files that found the chat encrypted: it goes on as an encrypted one, under the same
 * row and nonce. Null: it was not that.
 */
export function switchEncryptedSend(
  clientId: string,
  send: (payload: NewMessagePayload) => Promise<SendMessageResult>,
  error: unknown,
): Promise<unknown> | null {
  const run = outgoing.get(clientId);
  const runtime = runtimes.get(clientId);
  if (!run || !runtime || dmOf(runtime) === null || !foundEncrypted(error)) return null;
  run.send = send;
  return sendEncrypted(clientId);
}

/**
 * Retry under an unsent row whose files go, or now have to go, encrypted. Null: it is no such row, and the
 * caller retries it as any other.
 */
export function retryEncryptedSend(
  clientId: string,
  send: (payload: NewMessagePayload) => Promise<SendMessageResult>,
): Promise<unknown> | null {
  const entry = getPendingUpload(clientId);
  const run = outgoing.get(clientId);
  const runtime = runtimes.get(clientId);
  if (!entry || !run || !runtime) return null;
  if (!entry.sealed && !goesSealed(runtime, entry.files.map((f) => f.file))) return null;
  run.send = send;
  const queryKey = messagesQueryKeyFor(runtime.contextType, runtime.contextId);
  runtime.queryClient.setQueryData<MessagesInfiniteData>(queryKey, (old) => markOptimisticPending(old, clientId));
  return sendEncrypted(clientId).then(async () => {
    await postEncrypted(clientId);
  });
}

/** Files of a stored readable message whose chat is encrypted now: into a new sealed message. */
async function moveToSealed(clientId: string): Promise<void> {
  const entry = getPendingUpload(clientId);
  const run = outgoing.get(clientId);
  const runtime = runtimes.get(clientId);
  if (!entry?.messageId || !run || !runtime) return;
  const moved = entry.files.filter((f) => f.status === "failed");
  const messageId = entry.messageId;
  const emptied = moved.length === entry.files.length && !entry.hasText;
  const files = moved.map((f) => f.file);
  bindFiles(files);
  // First out of the old message, so that a second press moves nothing twice
  for (const f of moved) removePendingFile(clientId, f.localId);
  const { authorId, replyToId, directMessageGroupId } = run.payload;
  const sent = sendMessageWithAttachments({
    runtime,
    files,
    send: run.send,
    payload: {
      directMessageGroupId,
      authorId,
      spans: [],
      attachments: [],
      reactions: [],
      sentAt: new Date().toISOString(),
      // The reply moves with the files where nothing else is left of the old message
      ...(emptied && replyToId ? { replyToId } : {}),
    },
  });
  await enqueue(clientId, async () => {
    for (let i = 0; i < moved.length; i++) await releaseSlot(messageId);
  });
  const after = getPendingUpload(clientId);
  if (after && emptied) await discardEmptyMessage(clientId, runtime, messageId);
  else finishIfComplete(clientId);
  await sent;
}

export interface SendMessageWithAttachmentsOptions {
  runtime: AttachmentSendRuntime;
  payload: NewMessagePayload;
  files: File[];
  /** The raw socket send (useSendMessage). */
  send: (payload: NewMessagePayload) => Promise<SendMessageResult>;
}

/**
 * Sends a message with files: optimistic row first, then (once acked) the
 * uploads, in the background. Resolves with the send's result as soon as
 * the server acked (or refused) the message, not when the uploads finish.
 */
export async function sendMessageWithAttachments({
  runtime,
  payload,
  files,
  send,
}: SendMessageWithAttachmentsOptions): Promise<SendMessageResult> {
  const { queryClient } = runtime;
  const queryKey = messagesQueryKeyFor(runtime.contextType, runtime.contextId);
  const { clientNonce, clientId } = newSendIdentity(OPTIMISTIC_ID_PREFIX);
  const wirePayload: NewMessagePayload = { ...payload, clientNonce, attachments: [], pendingAttachments: files.length };
  const sealed = goesSealed(runtime, files);
  register(runtime, clientId, files, flattenText(payload.spans).trim() !== "", sealed);

  // Same scope guard as useOptimisticSendMessage: no optimistic row in a
  // window detached from the live edge (the own-send reset brings the
  // message in once its echo lands).
  const detached = isDetachedFromLiveEdge(queryClient.getQueryData<MessagesInfiniteData>(queryKey));
  const optimisticMessage: Message = {
    ...EMPTY_MESSAGE_FIELDS,
    ...wirePayload,
    authorId: wirePayload.authorId,
    id: clientId,
    clientId,
    sendStatus: "pending",
  };
  if (!detached) {
    queryClient.setQueryData<MessagesInfiniteData>(queryKey, (old) =>
      prependMessageToInfinite(old, optimisticMessage),
    );
  }

  outgoing.set(clientId, {
    payload: wirePayload,
    send,
    optimistic: optimisticMessage,
    held: false,
    posting: false,
    redone: false,
  });
  if (sealed) return sendEncrypted(clientId);

  inFlightClientIds.add(clientId);
  let result: SendMessageResult;
  try {
    result = await whileSending(
      clientId,
      () => send(wirePayload),
      (sent) => sent.messageId,
    );
  } finally {
    inFlightClientIds.delete(clientId);
  }

  if (dmOf(runtime) !== null && foundEncrypted(result.error) && outgoing.has(clientId)) {
    return sendEncrypted(clientId);
  }

  if (!detached) reconcileAfterSend(queryClient, queryKey, clientId, optimisticMessage, result);
  else if (!result.success) {
    // An ack can time out for a message the server did save: then its files still go up.
    const saved = findSavedByNonce(queryClient.getQueryData<MessagesInfiniteData>(queryKey), clientNonce);
    if (saved) {
      recordSlowmodeSavedSend(wirePayload.channelId, saved.sentAt, wirePayload.sentAt);
      result = { success: true, messageId: saved.id };
    }
  }
  if (result.success && result.messageId) {
    startAttachmentUploads(clientId, result.messageId, false);
  } else if (isDeletedWhileSending(result.error)) {
    forget(clientId);
  } else if (detached) {
    // No row to show the failure on: say so, and drop the files.
    runtime.notifyError?.(describeError(result.error, "Failed to send message"));
    forget(clientId);
  }
  return result;
}

export interface SendUnlistedWithAttachmentsOptions {
  /** Its context is the channel (or DM) the message is under; nothing is written into that list. */
  runtime: AttachmentSendRuntime;
  files: File[];
  hasText: boolean;
  /**
   * Sends the message itself with `pendingAttachments` slots (a thread reply over SEND_THREAD_REPLY): its id once
   * the server has it, or null when it was not sent.
   */
  send: (pendingAttachments: number) => Promise<string | null>;
}

/**
 * Sends a message that is in no message list of this cache (a thread reply: it arrives over the socket), then
 * uploads its files in the background, as `sendMessageWithAttachments` does. No optimistic row: the files are
 * registered under a fresh client id and found by the message's server id once it is known, so the reply's row
 * shows their progress, Retry and Remove (`usePendingUpload`). Resolves with the message id (or null) as soon as
 * the server answered, not when the uploads finish; a message that was not sent forgets its files.
 */
export async function sendUnlistedWithAttachments({
  runtime,
  files,
  hasText,
  send,
}: SendUnlistedWithAttachmentsOptions): Promise<string | null> {
  const { clientId } = newSendIdentity(OPTIMISTIC_ID_PREFIX);
  register(runtime, clientId, files, hasText);
  let messageId: string | null = null;
  try {
    messageId = await whileSending(
      clientId,
      () => send(files.length),
      (id) => id,
    );
  } finally {
    if (messageId === null) forget(clientId);
  }
  if (messageId !== null) startAttachmentUploads(clientId, messageId, false);
  return messageId;
}

/**
 * Binds the entry to the server's message id and starts uploading its
 * waiting files. Idempotent: called on the send's ack, on a successful
 * resend, and by the row when its message turned real some other way (a
 * late echo reconciled a row whose ack had timed out).
 */
export function startAttachmentUploads(clientId: string, messageId: string, sealed: boolean): void {
  let entry = getPendingUpload(clientId);
  if (!entry || entry.clientId !== clientId || !runtimes.has(clientId)) return;
  if (entry.messageId && entry.messageId !== messageId) return;
  if (entry.sealed) {
    // An encrypted message is on the server only with its files: this is its echo, and nothing is left to do
    if (sealed) return forget(clientId);
    // A readable one is stored without them (the answer to it was lost): they are handled as any of such a message
    unseal(clientId);
    entry = getPendingUpload(clientId)!;
  }
  if (!entry.messageId) updatePendingUpload(clientId, (e) => ({ ...e, messageId }));
  if (releasing.has(clientId)) return;
  for (const file of entry.files) {
    if (file.status === "waiting") void upload(clientId, file.localId);
  }
}

/** Whether this clientId has files this session is (or was) uploading. */
export function hasAttachmentSend(clientId: string): boolean {
  return runtimes.has(clientId);
}

/** How many files of the message still have to be attached (a resend's `pendingAttachments`). */
export function pendingAttachmentCount(clientId: string): number {
  return getPendingUpload(clientId)?.files.filter((f) => f.status !== "done").length ?? 0;
}

/** Retry a failed file: re-upload it, or only re-attach it when the upload itself had succeeded. */
export async function retryAttachment(clientId: string, localId: string): Promise<void> {
  const file = findFile(clientId, localId);
  const runtime = runtimes.get(clientId);
  if (!file || file.status !== "failed" || !runtime) return;
  if (getPendingUpload(clientId)?.sealed) {
    await uploadEncrypted(clientId, localId);
    await postEncrypted(clientId);
  } else if (goesSealed(runtime, [file.file])) {
    await moveToSealed(clientId);
  } else if (file.fileId) {
    updatePendingFile(clientId, localId, { status: "attaching", error: null });
    await attach(clientId, localId);
  } else {
    await upload(clientId, localId);
  }
}

/**
 * Remove a failed file, or cancel one still uploading: it's dropped, and
 * its slot on the server released. A message left with no text and no files
 * is deleted.
 */
export async function removeAttachment(clientId: string, localId: string): Promise<void> {
  const entry = getPendingUpload(clientId);
  const file = findFile(clientId, localId);
  const runtime = runtimes.get(clientId);
  if (!entry || !file || !runtime) return;
  const removable = entry.sealed
    ? file.status !== "attaching" && file.status !== "done"
    : file.status === "failed" || file.status === "uploading";
  if (!removable) return;
  abortControllers.get(fileKey(clientId, localId))?.abort();
  removePendingFile(clientId, localId);

  const messageId = entry.messageId;
  if (messageId) await enqueue(clientId, () => releaseSlot(messageId));

  const after = getPendingUpload(clientId);
  if (!after) return;
  if (after.files.length === 0 && !after.hasText) {
    await discardEmptyMessage(clientId, runtime, messageId);
    return;
  }
  // The message goes with the files that are left, or with its text alone
  if (after.sealed) await postEncrypted(clientId);
  else finishIfComplete(clientId);
}

async function releaseSlot(messageId: string): Promise<void> {
  try {
    await messagesControllerAddAttachment({ path: { id: messageId }, body: {}, throwOnError: true });
  } catch (error) {
    // Only the server's pending count is off; the message is fine.
    logger.warn("[attachmentSend] Failed to release an attachment slot:", error);
  }
}

async function discardEmptyMessage(
  clientId: string,
  runtime: AttachmentSendRuntime,
  messageId: string | null,
): Promise<void> {
  forget(clientId);
  const queryKey = messagesQueryKeyFor(runtime.contextType, runtime.contextId);
  if (!messageId) {
    runtime.queryClient.setQueryData<MessagesInfiniteData>(queryKey, (old) =>
      removeOptimisticMessage(old, clientId),
    );
    return;
  }
  try {
    await messagesControllerRemove({ path: { id: messageId }, throwOnError: true });
  } catch (error) {
    if (getHttpStatus(error) !== 404) {
      logger.warn("[attachmentSend] Failed to delete the emptied message:", error);
      runtime.notifyError?.("Couldn't delete the empty message");
      return;
    }
  }
  const where =
    runtime.contextType === VoiceSessionType.Dm
      ? { directMessageGroupId: runtime.contextId }
      : { channelId: runtime.contextId };
  await applyToMessage(runtime.queryClient, { id: messageId, ...where }, null);
}

/** How long signing out waits for the server to take the unfinished files back. */
const RELEASE_TIMEOUT_MS = 5000;

async function release(clientId: string, messageId: string, runtime: AttachmentSendRuntime): Promise<void> {
  // Queued behind an attach already under way, so that a file that made it counts.
  await enqueue(clientId, async () => {
    const entry = getPendingUpload(clientId);
    if (!entry) return;
    const unfinished = entry.files.filter((f) => f.status !== "done");
    for (let i = 0; i < unfinished.length; i++) {
      try {
        await messagesControllerAddAttachment({ path: { id: messageId }, body: {}, throwOnError: true });
      } catch (error) {
        logger.warn("[attachmentSend] Failed to release an attachment slot:", error);
      }
    }
    if (entry.hasText || entry.files.some((f) => f.status === "done")) return;
    try {
      await messagesControllerRemove({ path: { id: messageId }, throwOnError: true });
    } catch (error) {
      if (getHttpStatus(error) === 404) return;
      logger.warn("[attachmentSend] Failed to delete the emptied message:", error);
      runtime.notifyError?.(`Couldn't delete the empty message: ${describeError(error, "the server didn't answer")}`);
    }
  });
  forget(clientId);
}

/**
 * Signing out, while the session still works: stops the uploads, releases the server's slots for the files that
 * did not make it and deletes a message that leaves empty; a send still unanswered is waited for. Gives up after a few seconds; never rejects.
 */
export async function releaseAllAttachmentSends(): Promise<void> {
  const work = listPendingUploads().map(async (entry) => {
    const runtime = runtimes.get(entry.clientId);
    entry.files.forEach((f) => abortControllers.get(fileKey(entry.clientId, f.localId))?.abort());
    releasing.add(entry.clientId);
    // No message of an encrypted send is there before its files are
    if (entry.sealed) return forget(entry.clientId);
    // A send still unanswered: the server may well have the message, so wait for its id. An echo can bring that
    // where the answer does not.
    const messageId =
      entry.messageId ?? (await sending.get(entry.clientId)) ?? getPendingUpload(entry.clientId)?.messageId;
    // Not sent: the server has nothing to take back.
    if (!runtime || !messageId) return forget(entry.clientId);
    await release(entry.clientId, messageId, runtime);
  });
  let timer: ReturnType<typeof setTimeout> | undefined;
  await Promise.race([
    Promise.allSettled(work),
    new Promise<void>((resolve) => {
      timer = setTimeout(resolve, RELEASE_TIMEOUT_MS);
    }),
  ]);
  clearTimeout(timer);
}

/** Forget a message's uploads (its failed optimistic row was deleted). */
export function discardAttachmentSend(clientId: string): void {
  forget(clientId);
}

/**
 * Sign-out: abort every upload and forget every run and pending entry, so a
 * previous account's upload neither continues nor shows up under the next one.
 */
export function abortAllAttachmentSends(): void {
  const controllers = [...abortControllers.values()];
  abortControllers.clear();
  attachQueues.clear();
  runtimes.clear();
  sending.clear();
  releasing.clear();
  outgoing.clear();
  session += 1;
  clearPendingUploads();
  // After the entries are gone, so the aborted uploads find nothing to mark failed.
  controllers.forEach((c) => c.abort());
}

/** Test helper: forget every run. */
export function resetAttachmentSendsForTests(): void {
  sending.clear();
  releasing.clear();
  abortControllers.forEach((c) => c.abort());
  abortControllers.clear();
  attachQueues.clear();
  runtimes.clear();
  outgoing.clear();
  session += 1;
}
