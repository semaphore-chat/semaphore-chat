/**
 * A text channel's composer for the chat screen: one hook over the shared composer layer, so the screen
 * stays a view and a native shell can mirror the same model. It is built from the shared hooks: the draft
 * (`useComposerDraft`), whether the reader may write (`useComposerAvailability`),
 * typing (`useTypingEmitter`), mentions (`useMentionAutocomplete`, the caret from `useMentionHandling`), queued files
 * (`useFileAttachments`), the keys (`useComposerKeys`: the input-method guard first, then the mention list, Escape
 * cancels a reply, Enter sends on a keyboard) and building the message's spans (`parseMessageWithMentions`).
 *
 * Who the mention list offers: every member of the community in a public channel (`useMentionAutocomplete` reads
 * the community's members); in a private channel only the people in it, who can see it (as Discord; the old composer
 * offers everyone). The extras (PR 10d-C): text inserted at the caret (an emoji from the picker), a GIF sent at
 * once as its own message, pasted and dropped files into the tray, and ↑ in the empty field editing the reader's
 * last message (`onEditLastMessage`).
 *
 * A DM group's composer (`target: { kind: 'dm', dmGroupId }`): its own draft (`dm:<id>`),
 * available unless it is a 1:1 DM with someone the reader blocked (then a notice with Unblock, `useDmBlockedPartner`),
 * typing to the group, and the `@` list filtered locally from the group's members (`useDmMentionList`); no channels,
 * alias groups or custom emoji to resolve.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type RefObject } from 'react';
import { useQuery } from '@tanstack/react-query';
import {
  aliasGroupsControllerGetCommunityAliasGroupsOptions,
  channelsControllerGetMentionableChannelsOptions,
  directMessagesControllerFindDmGroupOptions,
} from '../../api-client/@tanstack/react-query.gen';
import { useAllCommunityMembers } from '../../hooks/useAllCommunityMembers';
import { useCommunityCustomEmojis } from '../../hooks/useCommunityCustomEmojis';
import { useComposerAvailability, type ComposerAvailability } from '../../hooks/useComposerAvailability';
import { useComposerDraft, useComposerFileRestore } from '../../hooks/useComposerDraft';
import { useMentionAutocomplete, type MentionSuggestion as ListedMention } from '../../hooks/useMentionAutocomplete';
import { useTypingEmitter } from '../../hooks/useTypingEmitter';
import { SpanType, type Span } from '../../types/message.type';
import { formatFileSize, formatTimeLeft } from '../../utils/format';
import { formatRoleList } from '../../utils/formatRoleList';
import { insertMention, parseMessageWithMentions, type UserMention, type ChannelMention } from '../../utils/mentionParser';
import { logger } from '../../utils/logger';
import { useCommunityChannels } from '../channels';
import { useComposerKeys } from './useComposerKeys';
import { useMentionableUserIds } from './useMentionableUserIds';
import { useFileAttachments } from './useFileAttachments';
import { useMentionHandling } from './useMentionHandling';
import { useDmMentionList } from './useDmMentionList';
import { useDmBlockedPartner } from './useDmBlockedPartner';
import { draftLength, useMessageLimit } from './messageLimit';
import { chatTargetContext, chatTargetId, chatTargetIds, resolveChatTarget, type ChatTargetArgs } from './chatTarget';
import { slowmodeWaitNow, useSlowmodePending, useSlowmodeWait } from '../slowmode';

export type ComposerNoticeKind = 'read-only' | 'no-permission' | 'timed-out' | 'banned' | 'blocked';

/** Why the reader cannot write here. `blocked` carries the partner to unblock. */
export type ComposerNoticeModel =
  | { kind: Exclude<ComposerNoticeKind, 'blocked'>; text: string }
  | { kind: 'blocked'; text: string; partnerId: string };

export const BLOCKED_DM_NOTICE = "You can't send messages to a user you blocked.";

/**
 * Why the reader cannot write here, in the old composer's words (`ComposerUnavailableNotice`). `blocked` is the 1:1
 * DM partner the reader blocked (`useDmBlockedPartner`; never set for a group DM or a channel): the notice offers
 * Unblock (#1259).
 */
export function composerNotice(
  availability: ComposerAvailability,
  blocked: { partnerId: string } | null = null,
): ComposerNoticeModel | null {
  if (blocked !== null) return { kind: 'blocked', text: BLOCKED_DM_NOTICE, partnerId: blocked.partnerId };
  const reason = availability.reason ? ` Reason: ${availability.reason}` : '';
  switch (availability.state) {
    case 'read-only': {
      const where = availability.channelName ? `#${availability.channelName}` : 'This channel';
      const who = availability.postingRoleNames ?? [];
      const text = who.length > 0 ? `${where} is read-only. Only ${formatRoleList(who)} can post.` : `${where} is read-only.`;
      return { kind: 'read-only', text: text + reason };
    }
    case 'no-permission':
      return {
        kind: 'no-permission',
        text:
          (availability.channelName
            ? `You can't send messages in #${availability.channelName}`
            : "You can't send messages in this channel") + reason,
      };
    case 'timed-out':
      return {
        kind: 'timed-out',
        text:
          (availability.remainingMs !== undefined
            ? `Timed out, ${formatTimeLeft(availability.remainingMs)} left`
            : "You're timed out in this community") + reason,
      };
    case 'banned':
      return { kind: 'banned', text: "You're banned from this community" + reason };
    default:
      return null;
  }
}

/** One queued file, as the tray draws it. */
export interface QueuedFileView {
  key: string;
  index: number;
  name: string;
  /** Its size, for people. */
  detail: string;
  /** A picture's preview (a data URL), once read. */
  preview?: string;
}

/** A listed mention; a DM's also carries the username (it shows the display name). */
type ListedOption = ListedMention & { username?: string };

export interface MentionListView {
  suggestions: readonly ListedMention[];
  activeIndex: number;
  loading: boolean;
  pick: (index: number) => void;
}

/** A `target` (a channel or a DM group), or the channel's `communityId` + `channelId`. */
export type UseChannelComposerOptions = ChatTargetArgs & ComposerOptions;

interface ComposerOptions {
  /**
   * A reply in this message's thread instead of a channel message: its own draft, the thread's posting permission,
   * no typing line (threads have none), and the words and files stay until the server has the reply (`send`
   * resolves true), since a thread shows no pending row.
   */
  thread?: { parentMessageId: string };
  /** The text field (the kit Composer's `ref`). */
  inputRef: RefObject<HTMLTextAreaElement | null>;
  /**
   * Sends the message (the shared upload-aware send), with the reply's id when replying. In a thread it resolves
   * true once the server has the reply (the composer clears then).
   */
  send: (content: string, spans: Span[], files: File[]) => Promise<void | boolean> | void;
  /** Tells the reader something failed or was refused (a toast). */
  onError: (message: string) => void;
  /** Touch first: Enter is a new line, never a send. */
  touch: boolean;
  /** Set while replying: Escape in the field cancels the reply. */
  onCancelReply?: () => void;
  /**
   * ↑ in the empty field with a hardware keyboard (no list open): edit the reader's last message. False when there
   * is none (the key then does nothing).
   */
  onEditLastMessage?: () => boolean;
  /** Files can't go into this conversation at all, and why (an encrypted chat). Queued ones stay; nothing is sent. */
  filesRefused?: string;
  /** An encrypted chat's own limit: why this can't go, or null. Nothing is sent while it says something. */
  tooLong?: (spans: Span[], replyToId: string | null) => string | null;
  /** The message being replied to, which the limit counts in. */
  replyToId?: string | null;
}

export function useChannelComposer({
  thread,
  inputRef,
  send,
  onError,
  touch,
  onCancelReply,
  onEditLastMessage,
  filesRefused,
  tooLong,
  replyToId = null,
  ...targetArgs
}: UseChannelComposerOptions) {
  const target = resolveChatTarget(targetArgs as ChatTargetArgs);
  const isChannel = target.kind === 'channel';
  const id = chatTargetId(target);
  // A DM has no community: every community query below stays off.
  const communityId = target.kind === 'channel' ? target.communityId : '';
  const draftKey = thread ? `thread:${thread.parentMessageId}` : `${isChannel ? 'channel' : 'dm'}:${id}`;
  const [text, setText, clearDraft] = useComposerDraft(draftKey);
  const [sending, setSending] = useState(false);
  const availability = useComposerAvailability({
    ...chatTargetContext(target),
    communityId: isChannel ? communityId : undefined,
    thread: thread !== undefined,
  });
  // A 1:1 DM with someone the reader blocked: a notice with Unblock instead of the field (#1259).
  const blockedPartner = useDmBlockedPartner(target.kind === 'dm' ? id : undefined);
  const canCompose = availability.state === 'ok' && blockedPartner === null;
  const canAttach = (availability.canAttach ?? true) && !filesRefused;
  const { handleKeyPress: emitTyping, sendTypingStop } = useTypingEmitter(thread ? {} : chatTargetIds(target));
  const keepUntilSent = thread !== undefined;
  const textRef = useRef(text);
  textRef.current = text;

  // --- Files ---
  const files = useFileAttachments();
  const { validationError, clearValidationError } = files;
  useComposerFileRestore(draftKey, files.restoreFiles);
  useEffect(() => {
    if (validationError) {
      onError(validationError);
      clearValidationError();
    }
  }, [validationError, onError, clearValidationError]);
  const attachUnavailableText = filesRefused ?? (availability.channelName
    ? `Attaching files is turned off in #${availability.channelName}`
    : 'Attaching files is turned off in this channel');
  const queued: QueuedFileView[] = files.selectedFiles.map((file, index) => ({
    key: `${index}:${file.name}:${file.size}:${file.lastModified}`,
    index,
    name: file.name,
    detail: formatFileSize(file.size),
    preview: files.filePreviews.get(index),
  }));

  // --- Mentions: the caret, the server-backed list, and what a sent message's spans resolve against ---
  const { cursorPosition, updateCursorPosition, setupCursorTracking } = useMentionHandling();
  useEffect(() => {
    setupCursorTracking(inputRef as RefObject<HTMLInputElement | null>);
  }, [setupCursorTracking, inputRef, canCompose]);
  // A private channel's list offers only its members (who can see it).
  const channels = useCommunityChannels(communityId, { enabled: isChannel });
  const listed = isChannel ? channels.all?.find((c) => c.id === id) : undefined;
  const slowmodeWait = useSlowmodeWait(isChannel ? id : null, listed?.slowmodeSeconds ?? 0);
  const slowmodePending = useSlowmodePending(isChannel ? id : null);
  const mentionable = useMentionableUserIds(listed ? { id: listed.id, isPrivate: listed.isPrivate === true, communityId } : null);
  const mentionHook = useMentionAutocomplete({
    communityId,
    text,
    cursorPosition,
    allowedUserIds: mentionable.ids,
    allowedLoading: mentionable.loading,
  });
  const { data: members = [] } = useAllCommunityMembers(communityId, { enabled: !!communityId });
  const { data: mentionableChannels = [] } = useQuery({
    ...channelsControllerGetMentionableChannelsOptions({ path: { communityId } }),
    enabled: !!communityId,
  });
  const { data: aliasGroups = [] } = useQuery({
    ...aliasGroupsControllerGetCommunityAliasGroupsOptions({ path: { communityId } }),
    enabled: !!communityId,
  });
  const { emojis: customEmojis } = useCommunityCustomEmojis(communityId);
  // A DM's mentions are its members (the group query).
  const { data: dmGroup } = useQuery({
    ...directMessagesControllerFindDmGroupOptions({ path: { id: isChannel ? '' : id } }),
    enabled: !isChannel,
  });
  const userMentions: UserMention[] = useMemo(
    () =>
      isChannel
        ? members
            .filter((member) => member.user)
            .map((member) => ({ id: member.user!.id, username: member.user!.username, displayName: member.user!.displayName || undefined }))
        : (dmGroup?.members ?? []).map((member) => ({
            id: member.user.id,
            username: member.user.username,
            displayName: member.user.displayName || undefined,
          })),
    [isChannel, members, dmGroup?.members],
  );
  const dmMentions = useDmMentionList({ enabled: !isChannel, text, cursorPosition, userMentions });
  const { close: closeDmMentions } = dmMentions;
  const closeMentionHook = mentionHook.close;
  const closeMentions = isChannel ? closeMentionHook : closeDmMentions;
  const mentionState = isChannel ? mentionHook.state : dmMentions.state;
  const listedMentions: readonly ListedOption[] = mentionState.suggestions;
  const channelMentions: ChannelMention[] = useMemo(
    () => mentionableChannels.map((channel) => ({ id: channel.id, name: channel.name })),
    [mentionableChannels],
  );
  const aliasMentions = useMemo(() => aliasGroups.map((group) => ({ id: group.id, name: group.name })), [aliasGroups]);
  const emojiMentions = useMemo(() => customEmojis.map((emoji) => ({ id: emoji.id, name: emoji.name })), [customEmojis]);

  // After a mention goes in, the caret goes after it once the field shows the new text.
  const pendingCaret = useRef<number | null>(null);
  useLayoutEffect(() => {
    const at = pendingCaret.current;
    const field = inputRef.current;
    if (at === null || field === null) return;
    pendingCaret.current = null;
    field.setSelectionRange(at, at);
    updateCursorPosition();
  }, [text, inputRef, updateCursorPosition]);

  const insertChosen = useCallback(
    (chosen: ListedOption | undefined) => {
      if (!chosen) return;
      const result = insertMention(text, cursorPosition, {
        type: chosen.type,
        // A DM's list shows display names and carries the username, which the send's spans resolve; a channel's
        // list shows usernames.
        username: chosen.type === 'user' ? (chosen.username ?? chosen.displayName) : undefined,
        specialKind: chosen.type === 'special' ? chosen.displayName : undefined,
        aliasName: chosen.type === 'alias' ? chosen.displayName : undefined,
      });
      pendingCaret.current = result.newCursorPosition;
      setText(result.newText);
      closeMentions();
    },
    [closeMentions, text, cursorPosition, setText],
  );
  const handleMentionSelect = useCallback((index: number) => insertChosen(listedMentions[index]), [insertChosen, listedMentions]);

  // --- The message's spans (what Send sends) and its length against the server's limit ---
  const spans = useMemo(() => {
    const parsed: Span[] = parseMessageWithMentions(text.trim(), userMentions, channelMentions, aliasMentions, emojiMentions);
    return parsed.length === 0 ? [{ type: SpanType.PLAINTEXT, text: '' }] : parsed;
  }, [text, userMentions, channelMentions, aliasMentions, emojiMentions]);
  const limit = useMessageLimit();
  const length = useMemo(() => draftLength(spans, limit), [spans, limit]);
  const tooLongNow = useMemo(
    () => (text.trim() === '' ? null : (tooLong?.(spans, replyToId) ?? null)),
    [tooLong, spans, replyToId, text],
  );

  // --- Send ---
  const sendingRef = useRef(false);
  const handleSend = useCallback(async () => {
    // Slow mode: the words and files stay until the wait is over. Read now, not as of the last render.
    if (isChannel && slowmodeWaitNow(id) !== null) return;
    const selected = files.selectedFiles;
    if (!text.trim() && selected.length === 0) return;
    // Nothing is thrown away: the files stay until they are taken out
    if (filesRefused && selected.length > 0) return onError(filesRefused);
    // Over the limit the server refuses it: Send is off and Enter does nothing (the counter says why).
    if (length.over || tooLongNow) return;
    // One send at a time, until the server answers (the old composer's rule, which optimistic sends rely on).
    if (sendingRef.current) return;
    sendingRef.current = true;
    setSending(true);
    try {
      const content = text.trim();
      // The send puts its pending row in the list at once (before it waits for the server): the field and the tray
      // clear now, as the old composer's do, and are never touched again by this send. What the reader types while
      // it waits for the server stays, whatever the answer.
      const sent = send(content, spans, selected);
      if (keepUntilSent) {
        // A thread shows no pending row: the words and files stay until the server has the reply. Then only what
        // was sent goes: the sent words (what was typed after them stays, so it is never sent twice) and the sent
        // files (files added meanwhile stay queued).
        closeMentions();
        const done = await sent;
        if (done === true) {
          const now = textRef.current;
          const lead = now.length - now.trimStart().length;
          if (now.trim() === content) clearDraft();
          else if (now.slice(lead).startsWith(content)) setText(now.slice(lead + content.length).trimStart());
          files.removeFiles(selected);
        }
        return;
      }
      clearDraft();
      files.clearFiles();
      closeMentions();
      // "Typing" ends with the send, not with the server's answer: a slow answer must not leave "is typing" up
      // for a message already in the list, nor cut off the indicator for the next message being typed.
      sendTypingStop();
      await sent;
    } catch (error) {
      logger.error('Failed to send message:', error);
      onError('Failed to send message. Please try again.');
    } finally {
      sendingRef.current = false;
      setSending(false);
    }
  }, [files, text, spans, length.over, isChannel, id, send, sendTypingStop, clearDraft, setText, closeMentions, onError, keepUntilSent, filesRefused, tooLongNow]);

  const { handleKeyPress } = useComposerKeys({
    inputRef: inputRef as RefObject<HTMLInputElement | null>,
    text,
    setText,
    selectedFiles: files.selectedFiles,
    isTouchDevice: touch,
    isChannel,
    mentionHook,
    dmMentionState: dmMentions.state,
    setDmMentionState: dmMentions.setState,
    handleDmInsertMention: insertChosen,
    closeDmMentions,
    handleMentionSelect,
    handleSend,
    onCancelReply,
    onEditLastMessage,
  });

  const onChange = useCallback(
    (value: string) => {
      setText(value);
      emitTyping();
      updateCursorPosition();
    },
    [setText, emitTyping, updateCursorPosition],
  );

  const addFiles = useCallback(
    (picked: File[]) => {
      if (!canAttach) {
        onError(attachUnavailableText);
        return;
      }
      files.handleFileDrop(picked);
    },
    [canAttach, attachUnavailableText, files, onError],
  );

  // An emoji from the picker goes where the caret was (the field keeps its selection while the picker is open),
  // replacing a selection; the caret goes after it. On a keyboard the field takes focus back (as the old composer;
  // on touch that would bring the on-screen keyboard back over the chat).
  const insertText = useCallback(
    (insert: string) => {
      const field = inputRef.current;
      const now = textRef.current;
      const start = Math.min(field?.selectionStart ?? now.length, now.length);
      const end = Math.min(field?.selectionEnd ?? now.length, now.length);
      pendingCaret.current = start + insert.length;
      setText(now.slice(0, start) + insert + now.slice(end));
      emitTyping();
      if (!touch) requestAnimationFrame(() => inputRef.current?.focus({ preventScroll: true }));
    },
    [inputRef, setText, emitTyping, touch],
  );

  // A GIF from the picker is sent at once as its own message, its link alone (as the old composer); the draft and
  // the queued files stay.
  const sendLink = useCallback(
    async (url: string) => {
      if (!canCompose || sendingRef.current) return;
      // Slow mode: the pick is not sent, so say why.
      const held = isChannel ? slowmodeWaitNow(id) : null;
      if (held !== null) {
        onError(held);
        return;
      }
      sendingRef.current = true;
      setSending(true);
      try {
        await send(url, [{ type: SpanType.PLAINTEXT, text: url }], []);
      } catch (error) {
        logger.error('Failed to send GIF:', error);
        onError('Failed to send message. Please try again.');
      } finally {
        sendingRef.current = false;
        setSending(false);
      }
    },
    [canCompose, isChannel, id, send, onError],
  );

  const mentions: MentionListView | null =
    canCompose && mentionState.isOpen
      ? {
          suggestions: listedMentions,
          activeIndex: mentionState.selectedIndex,
          loading: mentionState.isLoading,
          pick: handleMentionSelect,
        }
      : null;

  return {
    text,
    onChange,
    /** The caret moved (keys, a tap, a selection): the mention list follows it. */
    onCaretMove: updateCursorPosition,
    onKeyDown: (event: KeyboardEvent<HTMLTextAreaElement>) => {
      handleKeyPress(event);
      // The mention list takes its keys on the native event: tell the kit composer the key is taken.
      if (event.nativeEvent.defaultPrevented && !event.defaultPrevented) event.preventDefault();
    },
    send: handleSend,
    insertText,
    sendLink,
    /** Whether the reader can write here (no notice): the pickers are offered only then. */
    canCompose,
    sending,
    canSend: (text.trim() !== '' || files.selectedFiles.length > 0) && !length.over && !tooLongNow && slowmodeWait === null,
    /** Characters left, shown only in the last tenth of the limit (undefined hides it); negative is over. */
    counter: length.counter,
    /** Over the limit: nothing sends. */
    over: length.over,
    tooLong: tooLongNow,
    remaining: length.remaining,
    notice: composerNotice(availability, blockedPartner),
    channelName: availability.channelName,
    /** "Slow mode: you can send again in 42 s", while the channel is held; null when it is not. */
    slowmodeWait,
    /** A send to this channel has no answer yet: the wait may not stand. */
    slowmodePending,
    attach: {
      allowed: canAttach,
      unavailableText: attachUnavailableText,
      /** The hidden file input (the attach button clicks it). */
      inputRef: files.fileInputRef,
      onPicked: files.handleFileSelect,
      add: addFiles,
      queued,
      remove: files.handleRemoveFile,
    },
    mentions,
  };
}

export type ChannelComposer = ReturnType<typeof useChannelComposer>;
