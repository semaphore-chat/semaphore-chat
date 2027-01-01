/**
 * The chat's composer (PR 10c-2a): the kit `Composer` on the shared composer model (`data/chat/useChannelComposer`)
 * and the shared send (`hooks/useMessageFileUpload`). Its draft, mention list and queued files are its own state, so
 * typing re-renders only the composer, never a message row.
 *
 * The extras (PR 10d-C): the emoji button opens the emoji picker (it inserts at the caret), the GIF button the GIF
 * search (a pick is sent at once; only when the server has GIF search on), a pasted picture or file goes to the
 * tray, files dropped on the conversation too (`composerDrop`), and ↑ in the empty field edits the reader's last
 * message (`onEditLastMessage`). Neither picker is offered while the reader cannot write (the notice shows instead).
 */
import { replyBannerLine } from '../../../../data/chat/messageRowModel';
import { useCallback, useEffect, useId, useRef, useState, type JSX, type RefObject } from 'react';
import { useQuery } from '@tanstack/react-query';
import {
  AttachmentTile,
  Composer,
  IconButton,
  SuggestionList,
  useAnnounce,
  useKeyboardInset,
  useToasts,
  personColour,
  useWidthRange,
  type ComposerBanner,
  type ComposerNotice,
  type IconName,
  type Suggestion,
} from '../../../../kit';
import {
  instanceControllerGetPublicSettingsOptions,
  userControllerGetUserByIdOptions,
} from '../../../../api-client/@tanstack/react-query.gen';
import type { GifResultDto } from '../../../../api-client/types.gen';
import { pickText, type EmojiPick } from '../../../../data/chat/useEmojiPicker';
import { ACCEPTED_FILE_TYPES } from '../../../../constants/messages';
import { useChannelComposer, type ComposerNoticeKind } from '../../../../data/chat/useChannelComposer';
import { TOO_LONG } from '../../../../data/chat/encryptionWords';
import { bindFiles } from '../../../../e2ee/chat/fileUpload';
import { fitsEncrypted } from '../../../../e2ee/chat/outbox';
import { tooLongText } from '../../../../data/chat/messageLimit';
import { chatTargetContext, type ChatTarget } from '../../../../data/chat/chatTarget';
import { useThreadReplySend } from '../../../../data/chat/useThreadReplySend';
import { useTouchFirst } from '../../../../data/touchFirst';
import { useFriendActions } from '../../../../data/friends';
import { useMessageFileUpload } from '../../../../hooks/useMessageFileUpload';
import type { MentionSuggestion } from '../../../../hooks/useMentionAutocomplete';
import type { Message, Span } from '../../../../types/message.type';
import type { DropInto } from './composerDrop';
import { EmojiPickerSheet } from './EmojiPickerSheet';
import { GifPickerSheet, gifSendUrl } from './GifPickerSheet';

const NOTICE_ICON: Record<ComposerNoticeKind, IconName> = {
  'read-only': 'Megaphone',
  'no-permission': 'Lock',
  'timed-out': 'Shield',
  banned: 'Lock',
  blocked: 'Lock',
};

function toSuggestion(mention: MentionSuggestion): Suggestion {
  return {
    key: `${mention.type}:${mention.id}`,
    label: mention.displayName,
    detail: mention.subtitle,
    ...(mention.type === 'user' ? { avatar: { colour: personColour(mention.id) } } : { icon: mention.type === 'alias' ? 'Users' : 'Megaphone' }),
  };
}

export type ChatComposerProps = (
  | { target: ChatTarget; communityId?: undefined; channelId?: undefined }
  | { communityId: string; channelId: string; target?: undefined }
) & {
  me: string;
  /** The field: Escape in the message list comes back to it. */
  inputRef: RefObject<HTMLTextAreaElement | null>;
  /** The message being replied to, or null. */
  replyTo: Message | null;
  onCancelReply: () => void;
  /**
   * A reply in this message's thread (the thread view's composer): the thread's draft and send, no quote reply.
   * `onSent` runs once the server has the reply. Channels only (a DM has no threads).
   */
  thread?: { parentMessageId: string; onSent?: () => void };
  /** Files dragged over the conversation: the composer is the drop target. */
  dropActive?: boolean;
  /** Where the conversation's drop zone puts dropped files (set by the composer while it can take them). */
  dropInto?: DropInto;
  /** ↑ in the empty field (hardware keyboard): edit the reader's last message; false when there is none. */
  onEditLastMessage?: () => boolean;
  /** An encrypted DM: no GIFs; with `label` (the field's name) it is encrypted now, not only turning so. */
  encrypted?: { label?: string };
  /** Something was sent. */
  onWrite?: () => void;
};

const tooLongEncrypted = (spans: Span[], replyToId: string | null, files: readonly File[]) =>
  fitsEncrypted(spans, replyToId, files) ? null : TOO_LONG;

function useReplyBanner(replyTo: Message | null, onCancel: () => void): ComposerBanner | undefined {
  const { data: author } = useQuery({
    ...userControllerGetUserByIdOptions({ path: { id: replyTo?.authorId ?? '' } }),
    enabled: !!replyTo?.authorId,
  });
  if (replyTo === null) return undefined;
  const name = replyTo.webhook?.name ?? (author?.displayName || author?.username || 'a message');
  const line = replyBannerLine(replyTo.spans);
  return { kind: 'reply', title: `Replying to ${name}`, detail: line || undefined, cancelLabel: 'Cancel reply', onCancel };
}

export function ChatComposer(props: ChatComposerProps): JSX.Element {
  const { me, inputRef, replyTo, onCancelReply, thread, dropActive = false, dropInto, onEditLastMessage, encrypted, onWrite } = props;
  // A `target` (a channel or a DM group), or the channel's `communityId` + `channelId` (the thread's and the chat's).
  const target: ChatTarget = props.target ?? { kind: 'channel', channelId: props.channelId, communityId: props.communityId };
  const communityId = target.kind === 'channel' ? target.communityId : '';
  const channelId = target.kind === 'channel' ? target.channelId : '';
  const toasts = useToasts();
  const announce = useAnnounce();
  const onError = useCallback((message: string) => void toasts.show({ tone: 'danger', message }), [toasts]);
  const { handleSendMessage } = useMessageFileUpload({ ...chatTargetContext(target), authorId: me, onError });
  const range = useWidthRange();
  const touch = useTouchFirst(range);
  const keyboardUp = useKeyboardInset() > 0;
  const replyId = replyTo?.id;
  const sendInThread = useThreadReplySend({ parentMessageId: thread?.parentMessageId ?? '', channelId, onError });
  const threadId = thread?.parentMessageId;
  const onSent = thread?.onSent;
  const send = useCallback(
    async (content: string, spans: Span[], files: File[]) => {
      if (threadId !== undefined) {
        const sent = await sendInThread(content, spans, files);
        if (sent) onSent?.();
        return sent;
      }
      // The reply goes with this send; the banner closes at once (as the old composer).
      onCancelReply();
      onWrite?.();
      await handleSendMessage(content, spans, files, replyId);
    },
    [handleSendMessage, onCancelReply, replyId, threadId, sendInThread, onSent, onWrite],
  );
  const composer = useChannelComposer({
    target,
    thread: threadId !== undefined ? { parentMessageId: threadId } : undefined,
    inputRef,
    send,
    onError,
    touch,
    onCancelReply: replyTo !== null ? onCancelReply : undefined,
    replyToId: replyId ?? null,
    onEditLastMessage,
    tooLong: encrypted ? tooLongEncrypted : undefined,
  });
  const banner = useReplyBanner(replyTo, onCancelReply);
  const listId = `${useId()}-mentions`;
  const optionId = useCallback((index: number) => `${listId}-${index}`, [listId]);

  // A 1:1 DM with someone the reader blocked (#1259): the notice offers Unblock; once the block list refetches the
  // field comes back. A reply open when the block lands is cancelled (the edit in place is the screen's).
  const blockedPartnerId = composer.notice?.kind === 'blocked' ? composer.notice.partnerId : null;
  const { unblock } = useFriendActions();
  // The partner being unblocked, not a flag: the button stays busy until the block read refetches and the notice
  // goes (`useFriendActions` does not await its invalidation), so a second press cannot send a second unblock.
  // A failed unblock clears it; so does the notice changing to another partner or going away.
  const [unblockingId, setUnblockingId] = useState<string | null>(null);
  const unblocking = blockedPartnerId !== null && unblockingId === blockedPartnerId;
  const onUnblock = useCallback(async () => {
    if (blockedPartnerId === null || unblockingId === blockedPartnerId) return;
    setUnblockingId(blockedPartnerId);
    try {
      await unblock(blockedPartnerId);
    } catch {
      setUnblockingId(null);
      onError("Couldn't unblock. Try again.");
    }
  }, [blockedPartnerId, unblockingId, unblock, onError]);
  const replying = replyTo !== null;
  useEffect(() => {
    if (blockedPartnerId !== null && replying) onCancelReply();
  }, [blockedPartnerId, replying, onCancelReply]);
  // The notice has gone and the field is back: a keyboard reader goes into it (as after inserting a pick).
  // A notice that went away or changed partner ends that unblock's busy state, so blocking them again later shows a
  // usable Unblock.
  useEffect(() => {
    if (unblockingId !== null && unblockingId !== blockedPartnerId) setUnblockingId(null);
  }, [blockedPartnerId, unblockingId]);
  const wasBlocked = useRef(blockedPartnerId !== null);
  useEffect(() => {
    const blocked = blockedPartnerId !== null;
    if (wasBlocked.current && !blocked && !touch) {
      requestAnimationFrame(() => inputRef.current?.focus({ preventScroll: true }));
    }
    wasBlocked.current = blocked;
  }, [blockedPartnerId, touch, inputRef]);
  // The slow-mode line counts down each second: announce it once per wait, not every tick, and only once the send
  // has settled (a refused or failed one takes the wait away again).
  const slowmode = composer.slowmodeWait;
  const slowmodePending = composer.slowmodePending;
  const slowmodeAnnounced = useRef(false);
  useEffect(() => {
    if (slowmode === null) slowmodeAnnounced.current = false;
    else if (!slowmodePending && !slowmodeAnnounced.current) {
      slowmodeAnnounced.current = true;
      announce(slowmode);
    }
  }, [slowmode, slowmodePending, announce]);
  const notice: ComposerNotice | undefined =
    composer.notice === null
      ? undefined
      : {
          text: composer.notice.text,
          icon: NOTICE_ICON[composer.notice.kind],
          ...(blockedPartnerId === null
            ? {}
            : { action: { label: 'Unblock', onClick: () => void onUnblock(), busy: unblocking } }),
        };
  const { attach, mentions } = composer;

  // What is picked for an encrypted chat stays encrypted, whatever is chosen for the chat afterwards
  const sealing = encrypted?.label !== undefined;
  const picked = attach.files;
  useEffect(() => {
    if (sealing) bindFiles(picked);
  }, [sealing, picked]);

  // Dropped files go to this composer's tray.
  const addFiles = attach.add;
  useEffect(() => {
    if (dropInto === undefined) return;
    dropInto.current = addFiles;
    return () => {
      if (dropInto.current === addFiles) dropInto.current = null;
    };
  }, [dropInto, addFiles]);

  // The pickers: one open at a time, focus back on its button when it closes.
  const [picker, setPicker] = useState<'emoji' | 'gif' | null>(null);
  const emojiButton = useRef<HTMLButtonElement>(null);
  const gifButton = useRef<HTMLButtonElement>(null);
  const closePicker = useCallback(() => setPicker(null), []);
  const { insertText, sendLink } = composer;
  const pickEmoji = useCallback((pick: EmojiPick) => insertText(pickText(pick)), [insertText]);
  const pickGif = useCallback((gif: GifResultDto) => void sendLink(gifSendUrl(gif)), [sendLink]);
  const { data: publicSettings } = useQuery(instanceControllerGetPublicSettingsOptions());
  const gifSearch = publicSettings?.gifSearchEnabled === true && !encrypted;
  const label = encrypted?.label ? encrypted.label : thread !== undefined ? 'Reply in thread' : composer.channelName ? `Message #${composer.channelName}` : 'Message';

  return (
    <>
      {/* The channel's composer is where the channel shortcuts still work (`utils/shortcuts`); a thread's is not. */}
      <div data-shortcut-scope={thread === undefined ? 'composer' : undefined} style={{ display: 'contents' }}>
      <Composer
        ref={inputRef}
        label={label}
        value={composer.text}
        onChange={composer.onChange}
        onCaretMove={composer.onCaretMove}
        onKeyDown={composer.onKeyDown}
        onSubmit={() => void composer.send()}
        onPasteFiles={attach.add}
        dropTarget={{ active: dropActive, label: attach.allowed ? 'Drop files to attach them' : attach.unavailableText }}
        emoji={
          <>
            {gifSearch && (
              <IconButton
                ref={gifButton}
                icon="ImagePlay"
                label="Send a GIF"
                aria-disabled={slowmode !== null}
                onUnavailablePress={() => announce(slowmode ?? '')}
                onClick={() => setPicker('gif')}
              />
            )}
            <IconButton ref={emojiButton} icon="Smile" label="Add emoji" onClick={() => setPicker('emoji')} />
          </>
        }
        canSend={composer.canSend}
        counter={composer.counter}
        onSendUnavailablePress={() =>
          announce(
            composer.tooLong ?? (composer.over ? tooLongText(composer.remaining) : (slowmode ?? 'Write a message or attach a file first')),
          )
        }
        sending={composer.sending}
        submitOnEnter={!touch}
        cap={range === 'phone' ? (keyboardUp ? 'keyboard' : 'phone') : 'desktop'}
        onAttach={() => attach.inputRef.current?.click()}
        attachUnavailable={!attach.allowed}
        onAttachUnavailablePress={() => announce(attach.unavailableText)}
        banner={banner}
        notice={notice}
        slowmode={composer.tooLong ?? slowmode ?? undefined}
        attachments={
          attach.queued.length > 0 ? (
            <>
              {attach.queued.map((file) => (
                <AttachmentTile
                  key={file.key}
                  kind="file"
                  name={file.name}
                  detail={file.detail}
                  src={file.preview}
                  onRemove={() => attach.remove(file.index)}
                />
              ))}
            </>
          ) : undefined
        }
        popup={
          mentions === null
            ? undefined
            : { listId, activeId: mentions.suggestions.length > 0 ? optionId(mentions.activeIndex) : undefined }
        }
        suggestions={
          mentions === null ? undefined : (
            <SuggestionList
              id={listId}
              label="Mention suggestions"
              options={mentions.suggestions.map(toSuggestion)}
              activeIndex={mentions.activeIndex}
              optionId={optionId}
              onPick={mentions.pick}
              loading={mentions.loading}
            />
          )
        }
      />
      </div>
      {/* The attach button opens the system's file picker through this input. */}
      <input
        ref={attach.inputRef}
        type="file"
        multiple
        hidden
        accept={ACCEPTED_FILE_TYPES}
        onChange={attach.onPicked}
        data-testid="chat-composer-file-input"
      />
      {picker === 'emoji' && composer.canCompose && (
        <EmojiPickerSheet
          title="Add emoji"
          communityId={communityId}
          touch={touch}
          opener={emojiButton.current}
          onPick={pickEmoji}
          onDone={closePicker}
        />
      )}
      {picker === 'gif' && composer.canCompose && gifSearch && (
        <GifPickerSheet touch={touch} opener={gifButton.current} onPick={pickGif} onDone={closePicker} />
      )}
    </>
  );
}
