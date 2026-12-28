/**
 * A conversation (C4 I2b), `/direct-messages/:dmGroupId`: the chat on the three islands, at every width.
 * The inbox is beside it, the conversation's row current;
 * on a phone the chat is the pane and Back returns to the inbox.
 *
 * The centre is the channel chat's own pieces on a DM target (`useConversation`, `ChatComposer`, the rows and their
 * actions): the message list, the composer, the typing line, read marks and attachments. What a DM does not have is
 * left out: no pins (the server refuses them) and no threads, so there are no pinned
 * and no thread panels, and the header has no More menu. The header shows the other person (a 1:1) or the group's
 * compact name; the right island is the other person's profile or the group's members (`DmMembersIsland`).
 *
 * The body is keyed by the conversation, as the channel's is by community and channel: a switch starts the next one
 * with no typing line, draft, reply, edit or scroll left from the last.
 *
 * The conversation's call is read headlessly (`useDmCall`): the header offers voice and video joins, reading
 * Join call (Join with video) while someone else is in it or it rings, and under the header the prompt says
 * whose call you can join, who is calling, or that your own is coming back (design C4 V3). Joining from this
 * screen is allowed while you are in another call: the join moves you.
 *
 * While you are in this DM's call (or joining it), the call sits inline at the top of the conversation (C4 V3d,
 * `DmInlineCall` in the ChatPane `call` slot): split with the chat by default (full size on a phone), made full size
 * or hidden from its header row. The size is this visit's; the split's ratio is saved (`useDmStageRatio`, the old
 * DM page's key). While the call is shown its controls stand in for the frame's call bar, and the header's call
 * buttons make way for them; hidden, the bar comes back and the header offers "Show the call" (as does the bar's
 * Open call view, by navigating here with `showCall` state).
 */
import { retryFailedQueries } from '../../../socket-hub/messageSync';
import { useCallback, useContext, useEffect, useId, useMemo, useRef, useState, useSyncExternalStore, type JSX } from 'react';
import type { ChatPaneCallSize } from '../../../kit';
import { useLocation, useNavigate } from 'react-router-dom';
import { useQueryClient } from '@tanstack/react-query';
import {
  Avatar,
  AvatarStack,
  Button,
  ChatLine,
  ChatPane,
  Icon,
  IconButton,
  JumpToLatest,
  Skeleton,
  Stack,
  Text,
  TypingLine,
  personColour,
  useToasts,
  useWidthRange,
  visuallyHidden,
} from '../../../kit';
import { useConversation, type Conversation } from '../../../data/chat/useConversation';
import { createEditingStore } from '../../../data/chat/editingStore';
import { useReplyAndEdit } from '../../../data/chat/useReplyAndEdit';
import { useSeenBy } from '../../../data/chat/seenBy';
import { useDmBlockedPartner } from '../../../data/chat/useDmBlockedPartner';
import { useAttachmentOpener } from '../../../data/chat/useAttachmentOpener';
import { findLastEditableMessage } from '../../../data/chat/lastEditable';
import { isEncryptedChat } from '../../../data/chat/dmSend';
import { boxTitle, placeLines } from '../../../data/chat/encryptionModel';
import { useSendWhenOn } from '../../../data/chat/useSendWhenOn';
import { ComposerArea } from './chat/ComposerArea';
import * as words from '../../../data/chat/encryptionWords';
import { useChatEncryption } from '../../../data/chat/useChatEncryption';
import { useDmCall, type DmCall, type DmCallOutcome } from '../../../data/dmCall';
import { useDmStageRatio } from '../../../data/dmStageRatio';
import { dmConversationPath, INBOX_PATH } from '../../../data/inbox';
import { useBulkPresence } from '../../../data/members';
import { bulkPresenceOf } from '../../../data/presence';
import { useTouchFirst } from '../../../data/touchFirst';
import { VoiceSessionType } from '../../../contexts/VoiceContext';
import { UserProfileContext } from '../../../contexts/UserProfileContext';
import { useCurrentUser } from '../../../hooks/useCurrentUser';
import { useDmGroup } from '../../../hooks/useDmGroup';
import { useHapticFeedback } from '../../../hooks/useHapticFeedback';
import { useUsers } from '../../../hooks/useUser';
import { useSendMessage } from '../../../hooks/useSendMessage';
import { removeOptimisticRow, retryOptimisticMessage } from '../../../hooks/useOptimisticSendMessage';
import { useAuthenticatedImage } from '../../../hooks/useAuthenticatedImage';
import { getDmHeaderName, getDmOtherUser } from '../../../utils/dmHelpers';
import { getFileUrl } from '../../../utils/fileHelpers';
import { getHttpStatus } from '../../../utils/httpError';
import { logger } from '../../../utils/logger';
import type { Message } from '../../../types/message.type';
import { previousPathname } from '../../routeMemory';
import { useLoungeLinks } from '../links';
import { useScreenChrome, type LoungeParams, type LoungeScreenProps, type ThreeIslandsScreen } from '../screen';
import { DmMembersIsland } from '../pieces/DmMembersIsland';
import { DmCallPrompt } from './room/DmCallPrompt';
import { DmInlineCall } from './room/DmInlineCall';
import { ChatHeader } from './chat/ChatHeader';
import { ChatList } from './chat/ChatList';
import { ChatUnreadBar, useUnreadEscape } from './chat/ChatUnreadBar';
import { EncryptionBox, TurningNotice } from './chat/EncryptionBox';
import { StartOverDialog } from '../pieces/devices/StartOverDialog';
import { useStartOver } from '../../../data/startOver';
import { useSessions } from '../../../data/sessions';
import { useE2eeSource } from '../../../data/e2eeDevices';
import { removedMarks } from '../../../data/chat/encryptionModel';
import type { DevicesOffer } from '../../../e2ee/rules';
import { CallDialog, NoteDialog, StartedOverDialog, UseDevicesDialog } from './chat/EncryptionDialogs';
import { EncryptionLine, type LineReader } from './chat/EncryptionLine';
import { SeenBySheet } from './chat/SeenBySheet';
import { ChatRowContext, type ChatRowShared, type RowEncryption } from './chat/ChatRow';
import { ChatComposer } from './chat/ChatComposer';
import { MessageActionsSheet, type ActionsMenuPlacement } from './chat/MessageActionsSheet';
import { MessageMediaViewer, type ViewerRequest } from './chat/MessageMediaViewer';
import { ReactionPeopleSheet, type ReactionPeopleRequest } from './chat/ReactionPeopleSheet';
import { ReactionPickerSheet, type ReactionPickerRequest } from './chat/ReactionPickerSheet';
import { useComposerDrop } from './chat/composerDrop';
import { focusIsAtRest, hasKeyboardFocus } from './chat/focusRules';
import type { OpenActionsRequest } from '../../../kit';

/** Where the chat is: skeleton rows, the list, an empty conversation, or why it cannot be shown. */
type ChatFace = 'loading' | 'list' | 'empty' | 'gone' | 'noAccess' | 'error';

function faceOf(conversation: Conversation): ChatFace {
  if (conversation.isLoading) return 'loading';
  if (conversation.error) {
    const status = getHttpStatus(conversation.error);
    return status === 404 ? 'gone' : status === 403 ? 'noAccess' : 'error';
  }
  return conversation.orderedMessages.length > 0 ? 'list' : 'empty';
}

function LoadingRows(): JSX.Element {
  return (
    <Stack gap="lg">
      <span role="status">
        <Text variant="small" tone="secondary">
          Loading messages
        </Text>
      </span>
      {Array.from({ length: 6 }, (_, i) => (
        <Stack key={i} direction="row" gap="md">
          <Skeleton shape="circle" size="md" />
          <Stack gap="xs" fill>
            <Skeleton shape="text" lines={i % 2 === 0 ? 2 : 1} />
          </Stack>
        </Stack>
      ))}
    </Stack>
  );
}

function StateMessage({ title, line, action }: { title: string; line?: string; action?: JSX.Element }): JSX.Element {
  return (
    <Stack gap="sm" align="start">
      <Text variant="title" as="h2">
        {title}
      </Text>
      {line !== undefined && <Text tone="secondary">{line}</Text>}
      {action}
    </Stack>
  );
}

/** Back (a phone only) to the inbox: a step back when the inbox was the screen before, else a replace. */
function useDmBack(): { onBack: (() => void) | undefined; goInbox: () => void } {
  const navigate = useNavigate();
  const phone = useWidthRange() === 'phone';
  const onBack = useCallback(() => {
    if (previousPathname() === INBOX_PATH) navigate(-1);
    else navigate(INBOX_PATH, { replace: true });
  }, [navigate]);
  const goInbox = useCallback(() => navigate(INBOX_PATH, { replace: true }), [navigate]);
  return { onBack: phone ? onBack : undefined, goInbox };
}

/** "3 members", "1 member". */
function membersText(count: number): string {
  return count === 1 ? '1 member' : `${count} members`;
}

/**
 * The conversation's header: the other person's avatar, name and presence (a 1:1), or the group's avatars and
 * compact name with its member count. The title skeleton holds until the group (and the reader, whose name the
 * compact form leaves out) is known.
 */
function DmHeader({
  dmGroupId,
  call,
  onCall,
  onBack,
  onShowMembers,
  membersShown,
  inlineCall = null,
  onShowCall,
  encrypted,
  onShowDetails,
}: {
  dmGroupId: string;
  /** The header says so, and opens the details. */
  encrypted: boolean;
  onShowDetails: () => void;
  call: DmCall;
  onCall: (press: () => Promise<DmCallOutcome>) => void;
  /**
   * This DM's call is in the conversation: `shown` leaves the call buttons out (the call's own controls are on
   * screen), `hidden` offers "Show the call" in their place. Null: no call here, the start and join buttons.
   */
  inlineCall?: 'shown' | 'hidden' | null;
  onShowCall?: () => void;
  onBack?: () => void;
  onShowMembers?: () => void;
  membersShown?: boolean;
}): JSX.Element {
  const { data: group, error } = useDmGroup(dmGroupId);
  const { user } = useCurrentUser();
  const me = user?.id;
  const phone = useWidthRange() === 'phone';
  const presence = useBulkPresence(group !== undefined);
  const other = getDmOtherUser(group, me);
  const otherPresence = other === undefined ? null : bulkPresenceOf(presence.data, other.id);
  const otherOnline = otherPresence === null ? null : otherPresence !== 'offline';
  const { blobUrl } = useAuthenticatedImage(other?.avatarUrl ?? null);
  const groupFailure = error === null || error === undefined ? null : getHttpStatus(error);
  const unavailable = group === undefined && (groupFailure === 404 || groupFailure === 403);
  const groupName = getDmHeaderName(group, me);
  const title = unavailable ? 'Conversation' : (groupName ?? null);
  // One join at a time, and nothing to start while the group (and its name) is unknown or this call is coming back.
  const callBusy = groupName === undefined || call.mode === 'joining' || call.mode === 'rejoining' || call.pending;
  // A 1:1 DM with someone the reader blocked: no call to start or join (as Discord, which greys them; #1259).
  const blocked = useDmBlockedPartner(dmGroupId) !== null;
  const inCall = call.mode === 'available' || call.mode === 'ringing';
  const voiceLabel = inCall ? 'Join call' : 'Start call';
  const videoLabel = inCall ? 'Join with video' : 'Start video call';
  const voicePress = call.mode === 'available' ? call.join : () => call.start({ video: false });
  const elsewhereHintId = useId();
  const describedBy = call.elsewhere === null ? undefined : elsewhereHintId;
  const others = (group?.members ?? []).filter((member) => member.user.id !== me).map((member) => member.user);
  const groupPeople = (others.length > 0 ? others : (group?.members ?? []).map((member) => member.user)).map((member) => ({
    name: member.displayName || member.username,
    colour: personColour(member.id),
  }));

  const leading =
    unavailable ? undefined : group === undefined ? (
      <Skeleton shape="circle" size="md" />
    ) : group.isGroup ? (
      <span aria-hidden="true">
        <AvatarStack max={2} size="sm" people={groupPeople} />
      </span>
    ) : other !== undefined ? (
      <Avatar
        decorative
        name={other.displayName || other.username}
        src={blobUrl ?? undefined}
        colour={personColour(other.id)}
        presence={otherPresence ?? undefined}
      />
    ) : undefined;

  const subtitle =
    unavailable || group === undefined
      ? undefined
      : group.isGroup
        ? membersText(group.members?.length ?? 0)
        : otherOnline === null
          ? undefined
          : otherPresence === 'away'
            ? 'Idle'
            : otherOnline
              ? 'Online'
              : 'Offline';

  return (
    <ChatHeader
      title={title}
      subtitle={subtitle}
      leading={leading}
      isPrivate={false}
      mark={
        !encrypted || unavailable ? undefined : phone ? (
          // The name keeps the room on a phone
          <IconButton icon="MessageSquareLock" label={words.ENCRYPTED} variant="ghost" onClick={onShowDetails} />
        ) : (
          <Button variant="text" size="sm" startIcon={<Icon name="MessageSquareLock" size="sm" />} onClick={onShowDetails}>
            {words.ENCRYPTED}
          </Button>
        )
      }
      backLabel="Back to the inbox"
      membersLabel="Details"
      actions={
        unavailable || inlineCall === 'shown' ? undefined : inlineCall === 'hidden' ? (
          <IconButton icon="ChevronDown" label="Show the call" variant="ghost" onClick={onShowCall} />
        ) : (
          <Stack direction="row" gap="xs">
            {call.elsewhere !== null && (
              <span id={elsewhereHintId} style={visuallyHidden}>
                {`Joining moves you from ${call.elsewhere}`}
              </span>
            )}
            <IconButton
              icon="Phone"
              label={voiceLabel}
              variant="ghost"
              disabled={callBusy || blocked}
              aria-describedby={describedBy}
              onClick={() => onCall(voicePress)}
            />
            <IconButton
              icon="Video"
              label={videoLabel}
              variant="ghost"
              disabled={callBusy || blocked}
              aria-describedby={describedBy}
              onClick={() => onCall(() => call.start({ video: true }))}
            />
          </Stack>
        )
      }
      {...(onBack ? { onBack } : {})}
      {...(onShowMembers ? { onShowMembers } : {})}
      {...(membersShown === undefined ? {} : { membersShown })}
    />
  );
}

function DmChatBody({ dmGroupId, chatPath }: { dmGroupId: string; chatPath: string }): JSX.Element {
  const range = useWidthRange();
  const drop = useComposerDrop();
  const navigate = useNavigate();
  const location = useLocation();
  const queryClient = useQueryClient();
  const links = useLoungeLinks();
  const openProfile = useContext(UserProfileContext)?.openProfile;
  const toasts = useToasts();
  const call = useDmCall(dmGroupId);
  // The call inline: in this DM's call, joining it, or a join pressed here still on its way.
  const callHere = call.mode === 'inCall' || call.mode === 'joining' || call.pending;
  const defaultCallSize: ChatPaneCallSize = range === 'phone' ? 'full' : 'split';
  const [callSize, setCallSize] = useState<ChatPaneCallSize>(defaultCallSize);
  // A call that leaves the conversation takes its size with it: the next one starts at the default.
  const [sizedCall, setSizedCall] = useState(callHere);
  if (sizedCall !== callHere) {
    setSizedCall(callHere);
    if (!callHere) setCallSize(defaultCallSize);
  }
  const [callRatio, saveCallRatio] = useDmStageRatio();
  const onCall = useCallback(
    async (press: () => Promise<DmCallOutcome>) => {
      try {
        const outcome = await press();
        if (outcome !== 'failed') return;
        logger.error('Failed to join DM voice call:', outcome);
      } catch (error) {
        logger.error('Failed to join DM voice call:', error);
      }
      void toasts.show({ tone: 'danger', message: "Couldn't join the call. Try again." });
    },
    [toasts],
  );
  const reportOpenError = useCallback((message: string) => void toasts.show({ tone: 'danger', message }), [toasts]);
  const opener = useAttachmentOpener(reportOpenError);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const [editing] = useState(createEditingStore);
  const haptics = useHapticFeedback();
  const hapticsRef = useRef(haptics);
  hapticsRef.current = haptics;
  const { data: group, error: groupError } = useDmGroup(dmGroupId);
  const conversation = useConversation({ target: { kind: 'dm', dmGroupId }, chatPath });
  useUnreadEscape({ conversation, noun: 'conversation', enabled: !(callHere && callSize === 'full') });
  const { rightOpen, setRightOpen, showRight, panel: shownPanel } = useScreenChrome();
  // A cached group still stands when a refetch fails for another reason; a 403/404 is the conversation itself being
  // gone or closed to this reader, and then there is nothing to write to.
  const groupFailure = groupError === null || groupError === undefined ? null : getHttpStatus(groupError);
  const groupUnavailable = groupFailure === 404 || groupFailure === 403;
  const writable = !conversation.error && !groupUnavailable;
  const writableRef = useRef(writable);
  writableRef.current = writable;

  // A message's actions: one host for the list; a Menu when the device is not touch-first.
  const [actionsFor, setActionsFor] = useState<Message | null>(null);
  const [actionsMenu, setActionsMenu] = useState<ActionsMenuPlacement | undefined>(undefined);
  const actionsRow = useRef<HTMLElement | null>(null);
  const touchRef = useRef(true);
  const openActions = useCallback((message: Message, request: OpenActionsRequest, anchor?: HTMLElement | null) => {
    if (!writableRef.current) return;
    const active = document.activeElement;
    actionsRow.current = active instanceof HTMLElement ? active : null;
    if (request.via === 'touch') hapticsRef.current.longPress();
    setActionsMenu(
      touchRef.current || request.via === 'touch'
        ? undefined
        : { anchor: anchor ?? actionsRow.current, ...(request.via === 'pointer' ? { point: { x: request.x, y: request.y } } : {}) },
    );
    setActionsFor(message);
  }, []);
  const closeActions = useCallback(() => setActionsFor(null), []);
  const [viewer, setViewer] = useState<ViewerRequest | null>(null);
  const openViewer = useCallback((message: Message, fileId: string) => setViewer({ message, fileId }), []);
  const closeViewer = useCallback(() => setViewer(null), []);
  const [reactionPeople, setReactionPeople] = useState<ReactionPeopleRequest | null>(null);
  const showReactions = useCallback(
    (message: Message, reactionKey?: string, returnTo?: HTMLElement | null) =>
      setReactionPeople({ message, ...(reactionKey ? { reactionKey } : {}), returnTo: returnTo ?? null }),
    [],
  );
  const showReactionsFromActions = useCallback(
    (message: Message) => showReactions(message, undefined, actionsRow.current),
    [showReactions],
  );
  const closeReactions = useCallback(() => setReactionPeople(null), []);
  // "Seen by" under your newest message, and the list its line opens (for which message, and the row to return
  // focus to; null: closed).
  const seen = useSeenBy(dmGroupId, conversation.orderedMessages, conversation.me, conversation.reachesPresent);
  const [seenFrom, setSeenFrom] = useState<{ messageId: string; row: HTMLElement | null } | null>(null);
  // The line moved to another message, or went: the list closes, and stays closed.
  if (seenFrom !== null && seen?.messageId !== seenFrom.messageId) setSeenFrom(null);
  const seenRef = useRef(seen);
  seenRef.current = seen;
  const showSeenBy = useCallback((row: HTMLElement | null) => {
    if (seenRef.current !== null) setSeenFrom({ messageId: seenRef.current.messageId, row });
  }, []);
  const closeSeenBy = useCallback(() => setSeenFrom(null), []);
  const [reactionPicker, setReactionPicker] = useState<ReactionPickerRequest | null>(null);
  const moreReactions = useCallback((message: Message) => setReactionPicker({ message, returnTo: actionsRow.current }), []);
  const closeReactionPicker = useCallback(() => setReactionPicker(null), []);
  const pickReaction = useCallback((message: Message, returnTo: HTMLElement | null) => setReactionPicker({ message, returnTo }), []);
  const touch = useTouchFirst(range);
  touchRef.current = touch;

  // Reply (the shared quote-reply state): sending goes through the composer.
  const { replyToMessage, handleQuoteReply, handleCancelReply } = useReplyAndEdit({
    contextType: VoiceSessionType.Dm,
    contextId: dmGroupId,
  });
  const focusComposer = useCallback(() => {
    requestAnimationFrame(() => inputRef.current?.focus({ preventScroll: true }));
  }, []);
  const onReply = useCallback(
    (message: Message) => {
      handleQuoteReply(message);
      focusComposer();
    },
    [handleQuoteReply, focusComposer],
  );
  const onReplyRef = useRef(onReply);
  onReplyRef.current = onReply;
  const replyFromRow = useCallback((message: Message) => onReplyRef.current(message), []);
  const onEdit = useCallback((message: Message) => editing.start(message.id), [editing]);
  // A block of the partner lands (here or from another device): an edit open in place is cancelled, as the reply is
  // by the composer, which now shows the blocked notice (#1259).
  const blocked = useDmBlockedPartner(dmGroupId) !== null;
  useEffect(() => {
    if (!blocked) return;
    const open = editing.current();
    if (open !== null) editing.stop(open);
  }, [blocked, editing]);

  // ↑ in the empty composer: the reader's newest editable message opens in place, scrolled into view.
  const orderedRef = useRef(conversation.orderedMessages);
  orderedRef.current = conversation.orderedMessages;
  const listRef = conversation.listRef;
  const me = conversation.me;
  const editLastMessage = useCallback((): boolean => {
    const last = findLastEditableMessage([...orderedRef.current].reverse(), me, isEncryptedChat(dmGroupId));
    if (last === null) return false;
    editing.start(last.id);
    listRef.current?.scrollToMessage(last.id);
    return true;
  }, [editing, listRef, me, dmGroupId]);
  const escapeToInput = useCallback(() => inputRef.current?.focus({ preventScroll: true }), []);

  // One sender for the list's Retry (read through a ref, so the rows' shared context stays stable).
  const { sendMessage: rawSend } = useSendMessage(VoiceSessionType.Dm);
  const rawSendRef = useRef(rawSend);
  rawSendRef.current = rawSend;
  const retrySend = useCallback((message: Message) => retryOptimisticMessage(queryClient, rawSendRef.current, message), [queryClient]);
  const removeFailed = useCallback((message: Message) => removeOptimisticRow(queryClient, message), [queryClient]);

  const navigateRef = useRef(navigate);
  navigateRef.current = navigate;
  const openProfileRef = useRef(openProfile);
  openProfileRef.current = openProfile;
  const hasProfile = openProfile !== undefined;
  const showMessage = useCallback(
    (messageId: string) => navigateRef.current(`${chatPath}?highlight=${messageId}`, { replace: true }),
    [chatPath],
  );
  const openPath = useCallback((path: string) => navigateRef.current(path), []);
  const openProfileStable = useCallback((userId: string) => openProfileRef.current?.(userId), []);
  const segments = useMemo(
    () => ({
      fileUrl: getFileUrl,
      channelHref: (target: { communityId: string; id: string }) => links.channel(target.communityId, target.id),
    }),
    [links],
  );
  // Encryption: what stands in the composer's place, the lines, and what can't be done yet.
  const others = (group?.members ?? []).filter((member) => member.user.id !== conversation.me);
  const otherUser = others.length === 1 ? others[0].user : null;
  const otherName = otherUser?.displayName || otherUser?.username || '';
  const encryption = useChatEncryption({
    chat: dmGroupId,
    other: otherUser?.id ?? null,
    me: conversation.me,
    kind: group === undefined ? null : { isGroup: group.isGroup, others: others.length },
    onFailed: (message) => void toasts.show({ tone: 'danger', message }),
  });
  const { box, view, snapshot, can } = encryption;
  const boxed = box.kind !== 'none';
  const hasOlder = !!conversation.list.continuationToken;
  const reachesPresent = conversation.reachesPresent;
  const placed = useMemo(
    () => placeLines(conversation.orderedMessages, view?.lines ?? [], { hasOlder, reachesPresent }),
    [conversation.orderedMessages, view?.lines, hasOlder, reachesPresent],
  );
  const lineReader = useMemo<LineReader>(
    () => ({ me: conversation.me, device: snapshot.deviceId, name: otherName }),
    [conversation.me, snapshot.deviceId, otherName],
  );
  const tells = snapshot.tells;
  const settingsChanged = tells.find((tell) => tell.what.type === 'settings_changed' && tell.what.chat === dmGroupId);
  const restarted = tells.find((tell) => tell.what.type === 'started_over' && tell.what.user === otherUser?.id);
  const tail = useMemo(
    () => (settingsChanged ? <ChatLine key="settings" tone="neutral" title={words.SETTINGS_CHANGED} /> : undefined),
    [settingsChanged],
  );
  // The line about the settings was seen: it is gone on the next visit
  const seenTells = useRef<number[]>([]);
  seenTells.current = settingsChanged ? [settingsChanged.id] : [];
  const dismissRef = useRef(encryption.dismiss);
  dismissRef.current = encryption.dismiss;
  useEffect(() => () => seenTells.current.forEach((id) => dismissRef.current(id)), []);
  const onWrite = useCallback(() => {
    if (restarted) dismissRef.current(restarted.id);
  }, [restarted]);
  const [restartOpen, setRestartOpen] = useState(false);
  // Calls aren't encrypted: asked each time
  const [pendingCall, setPendingCall] = useState<(() => Promise<DmCallOutcome>) | null>(null);
  const startCall = useCallback(
    (press: () => Promise<DmCallOutcome>) => {
      if (encryption.marked) setPendingCall(() => press);
      else void onCall(press);
    },
    [encryption.marked, onCall],
  );
  // What the rows of an encrypted chat say and offer
  const source = useE2eeSource();
  const removedNow = useSyncExternalStore(source.subscribeRemoved, source.removed);
  const fromRemoved = useMemo(
    () =>
      removedMarks(
        conversation.orderedMessages,
        (row) => !!row.sealedState?.device && removedNow.has(`${row.authorId} ${row.sealedState.device}`),
      ),
    [conversation.orderedMessages, removedNow],
  );
  useSendWhenOn(conversation.orderedMessages, view, retrySend);
  const needsDeviceName = conversation.orderedMessages.some((row) => row.sendBlocked?.why === 'removing');
  const { sessions } = useSessions({ enabled: needsDeviceName });
  const removingSession = snapshot.devices.find((device) => device.removing)?.sessionId;
  const removing = needsDeviceName
    ? (sessions.find((session) => session.id === removingSession)?.deviceName ?? null)
    : null;
  const [note, setNote] = useState<{ title: string; lines: readonly string[] } | null>(null);
  /** As it was when the dialog was opened: that is what the tap says. */
  const [useDevices, setUseDevices] = useState<{ offer: DevicesOffer; message?: string } | null>(null);
  const startOver = useStartOver();
  const encryptionRef = useRef(encryption);
  encryptionRef.current = encryption;
  const startOverRef = useRef(startOver);
  startOverRef.current = startOver;
  const rowEncryption = useMemo<RowEncryption>(
    () => ({
      name: otherName,
      view,
      removing,
      useDevices: (offer, message) => setUseDevices({ offer, message }),
      startOver: () => startOverRef.current.open(),
      turnOn: () => void encryptionRef.current.turn(true),
      note: (title, lines) => setNote({ title, lines }),
      phase: snapshot.phase,
      why: snapshot.why,
    }),
    [otherName, view, removing, snapshot.phase, snapshot.why],
  );
  const shared = useMemo<ChatRowShared>(
    () => ({
      encryption: rowEncryption,
      me: conversation.me,
      communityId: '',
      writable,
      segments,
      showMessage,
      openPath,
      ...(hasProfile ? { openProfile: openProfileStable } : {}),
      opener,
      openActions,
      pointerFirst: !touch,
      reply: replyFromRow,
      pickReaction,
      openViewer,
      showReactions,
      showSeenBy,
      editing,
      retrySend,
      removeFailed,
      reactionsClosed: !can.react,
    }),
    [
      rowEncryption,
      can.react,
      conversation.me,
      writable,
      segments,
      showMessage,
      openPath,
      hasProfile,
      openProfileStable,
      opener,
      openActions,
      touch,
      replyFromRow,
      pickReaction,
      openViewer,
      showReactions,
      showSeenBy,
      editing,
      retrySend,
      removeFailed,
    ],
  );

  const { onBack, goInbox } = useDmBack();
  const typingUsers = useUsers(conversation.typingUserIds);
  const typingNames = conversation.typingUserIds.map((_, i) => {
    const user = typingUsers[i]?.data;
    return user?.displayName || user?.username || 'Someone';
  });

  const face: ChatFace =
    groupUnavailable && group === undefined ? (groupFailure === 404 ? 'gone' : 'noAccess') : faceOf(conversation);

  // Members: a toggle for the island at wide, the Sheet below it (as the channel chat's).
  const membersShown = range === 'wide' ? rightOpen && shownPanel === null : undefined;
  const onMembers = useCallback(() => {
    if (membersShown === true) {
      setRightOpen(false);
      return;
    }
    if (range === 'wide') {
      (shownPanel?.closeAll ?? shownPanel?.onClose)?.();
      setRightOpen(true);
      return;
    }
    showRight();
  }, [membersShown, range, setRightOpen, shownPanel, showRight]);
  const showDetails = useCallback(() => {
    if (membersShown !== true) onMembers();
  }, [membersShown, onMembers]);

  // B4: at wide, on a pointer-first device, the composer takes focus once on entry (unless the reader is elsewhere).
  const composerShown = writable && (face === 'list' || face === 'empty');
  const entryFocused = useRef(false);
  useEffect(() => {
    if (touch || !composerShown || entryFocused.current) return;
    const handle = requestAnimationFrame(() => {
      entryFocused.current = true;
      if (range !== 'wide') return;
      const active = document.activeElement;
      if (active?.closest('[role="dialog"], [aria-modal="true"]')) return;
      const pressed = active !== null && active.closest('nav') !== null && !hasKeyboardFocus(active);
      if (!focusIsAtRest(active) && !pressed) return;
      inputRef.current?.focus({ preventScroll: true });
    });
    return () => cancelAnimationFrame(handle);
  }, [touch, range, composerShown]);
  const retry = useCallback(() => {
    retryFailedQueries(queryClient);
  }, [queryClient]);

  const lines = [...placed.after.map((line) => <EncryptionLine key={line.number} line={line} reader={lineReader} />), tail];
  const state =
    face === 'loading' ? (
      <LoadingRows />
    ) : face === 'empty' ? (
      <Stack gap="sm">
        {lines}
        <StateMessage title="No messages yet." line="Start the conversation!" />
      </Stack>
    ) : face === 'gone' ? (
      <StateMessage
        title="Conversation not found"
        line="It may have been deleted, or the link is wrong."
        action={<Button onClick={goInbox}>Go to your inbox</Button>}
      />
    ) : face === 'noAccess' ? (
      <StateMessage
        title="You don't have access to this conversation"
        line="You're not a member of this conversation."
        action={<Button onClick={goInbox}>Go to your inbox</Button>}
      />
    ) : face === 'error' ? (
      <StateMessage title="Couldn't load messages" action={<Button onClick={retry}>Try again</Button>} />
    ) : undefined;

  // The prompt under the header: someone in the call, the ring for this DM, or this DM's call coming back.
  const promptMode =
    call.mode === 'available' || call.mode === 'ringing' || call.mode === 'rejoining' ? call.mode : null;
  const ringing = promptMode === 'ringing';
  const promptPeople = ringing
    ? call.prompt === null
      ? []
      : [{ name: call.prompt.callerName }]
    : call.people.people.map((person) => ({ name: person.name, colour: personColour(person.id) }));
  const callPrompt =
    promptMode === null ? undefined : (
      <DmCallPrompt
        mode={promptMode}
        people={promptPeople}
        {...(promptMode === 'available' ? { count: call.people.count } : {})}
        {...(ringing && call.prompt !== null ? { caller: call.prompt.callerName } : {})}
        elsewhere={call.elsewhere}
        {...(promptMode === 'rejoining'
          ? {}
          : {
              onJoin: () => {
                if (ringing) void onCall(async () => ((await call.prompt?.accept()) === 'joined' ? 'joined' : 'failed'));
                else startCall(call.join);
              },
            })}
        {...(ringing ? { onDecline: () => call.prompt?.decline() } : {})}
      />
    );

  const showCall = useCallback(() => setCallSize(range === 'phone' ? 'full' : 'split'), [range]);
  // Open call view on the call bar brings the reader here with `showCall`: the same conversation, so nothing
  // remounts and the call may be hidden here; this shows it again (split, or full on a phone).
  const showCallRef = useRef(showCall);
  showCallRef.current = showCall;
  const callHereRef = useRef(callHere);
  callHereRef.current = callHere;
  const showCallRequested = (location.state as { showCall?: boolean } | null)?.showCall === true;
  useEffect(() => {
    if (showCallRequested && callHereRef.current) showCallRef.current();
  }, [location.key, showCallRequested]);
  const callName = getDmHeaderName(group, conversation.me) ?? 'Call';
  const inlineCall = callHere ? (
    <DmInlineCall
      dmGroupId={dmGroupId}
      name={callName}
      size={callSize}
      onSize={setCallSize}
      joining={call.pending && call.mode !== 'inCall'}
    />
  ) : undefined;

  const header = (
    <Stack gap="sm">
      <DmHeader
        dmGroupId={dmGroupId}
        call={call}
        onCall={startCall}
        encrypted={encryption.marked}
        onShowDetails={showDetails}
        inlineCall={callHere ? (callSize === 'hidden' ? 'hidden' : 'shown') : null}
        onShowCall={showCall}
        {...(onBack ? { onBack } : {})}
        {...(group === undefined || face === 'gone' || face === 'noAccess' ? {} : { onShowMembers: onMembers })}
        {...(membersShown === undefined ? {} : { membersShown })}
      />
      {callPrompt}
    </Stack>
  );

  return (
    <ChatRowContext value={shared}>
      <ChatPane
        header={header}
        call={inlineCall}
        callSize={callSize}
        {...(callRatio === undefined ? {} : { callRatio })}
        onCallRatio={saveCallRatio}
        state={state}
        list={
          face === 'list' ? (
            <ChatList
              fromRemoved={fromRemoved}
              conversation={conversation}
              onEscapeToInput={escapeToInput}
              seen={seen}
              lines={placed}
              lineReader={lineReader}
              tail={tail}
            />
          ) : undefined
        }
        unread={face === 'list' && conversation.unreadBar ? <ChatUnreadBar bar={conversation.unreadBar} noun="conversation" /> : undefined}
        typing={<TypingLine names={typingNames} />}
        jump={
          face === 'list' && conversation.jump.shown ? (
            <JumpToLatest onJump={conversation.jump.onJump} newCount={conversation.jump.newCount} />
          ) : undefined
        }
        announcement={conversation.announcement}
        dropZone={boxed ? undefined : drop.dropZone}
        composer={
          !composerShown ? undefined : (
            <ComposerArea
              title={boxTitle(box, { me: conversation.me, name: otherName, deviceId: snapshot.deviceId })}
              box={<EncryptionBox encryption={encryption} me={conversation.me} name={otherName} />}
              inputRef={inputRef}
            >
              {!boxed && (
                <>
                  {encryption.marked && view?.nobodyCanRead && <ChatLine tone="neutral" title={words.nobodyCanRead(otherName)} />}
                  <TurningNotice encryption={encryption} />
                  {restarted && (
                    <Stack direction="row" gap="xs" justify="center">
                      <Button variant="text" size="sm" startIcon={<Icon name="RotateCcw" size="sm" />} onClick={() => setRestartOpen(true)}>
                        {words.startedOverLine(otherName)}
                      </Button>
                    </Stack>
                  )}
                </>
              )}
              <ChatComposer
                target={{ kind: 'dm', dmGroupId }}
                me={conversation.me}
                inputRef={inputRef}
                replyTo={replyToMessage}
                onCancelReply={handleCancelReply}
                dropActive={!boxed && drop.active}
                dropInto={boxed ? undefined : drop.into}
                onEditLastMessage={editLastMessage}
                onWrite={onWrite}
                // Also while it is being turned on: no files and no GIFs from then
                {...(encryption.marked || !can.files
                  ? { encrypted: encryption.marked ? { label: words.encryptedMessageTo(otherName) } : {} }
                  : {})}
              />
            </ComposerArea>
          )
        }
      />
      <NoteDialog title={note?.title ?? ''} lines={note?.lines ?? []} open={note !== null} onClose={() => setNote(null)} />
      <UseDevicesDialog
        name={useDevices?.offer.user === conversation.me ? null : otherName}
        open={useDevices !== null}
        onClose={() => setUseDevices(null)}
        onConfirm={() => useDevices && void encryption.useServerDevices(useDevices.offer, useDevices.message)}
      />
      <StartOverDialog startOver={startOver} />
      <StartedOverDialog name={otherName} open={restartOpen} onClose={() => setRestartOpen(false)} />
      <CallDialog
        name={otherName}
        open={pendingCall !== null}
        onClose={() => setPendingCall(null)}
        onConfirm={() => pendingCall && void onCall(pendingCall)}
      />
      <MessageActionsSheet
        message={actionsFor}
        me={conversation.me}
        communityId=""
        menu={actionsMenu}
        onDone={closeActions}
        onReply={onReply}
        onEdit={onEdit}
        onShowReactions={showReactionsFromActions}
        onMoreReactions={moreReactions}
      />
      <ReactionPickerSheet request={reactionPicker} me={conversation.me} communityId="" touch={touch} onDone={closeReactionPicker} />
      <MessageMediaViewer request={viewer} opener={opener} onDone={closeViewer} />
      <SeenBySheet open={seenFrom !== null} seen={seen} opener={seenFrom?.row ?? null} onClose={closeSeenBy} />
      <ReactionPeopleSheet request={reactionPeople} me={conversation.me} emoji={segments} onDone={closeReactions} />
    </ChatRowContext>
  );
}

/** The route's title: the conversation's compact name, or null until it can be told. */
export function useDmConversationTitle(params: LoungeParams): string | null {
  const { data: group } = useDmGroup(params.dmGroupId ?? '');
  const { user } = useCurrentUser();
  return getDmHeaderName(group, user?.id) ?? null;
}

/**
 * The screen's centre: one conversation per DM group (a switch starts the next one fresh). It reads the path for
 * `chatPath`, so a `?highlight=` jump clears back onto the conversation's own route.
 */
export function DmConversation({ params }: LoungeScreenProps): JSX.Element {
  const dmGroupId = params.dmGroupId ?? '';
  // The chat's own path (where clearing `?highlight=` leads): the conversation's route.
  return <DmChatBody key={dmGroupId} dmGroupId={dmGroupId} chatPath={dmConversationPath(dmGroupId)} />;
}

const dmConversationScreen: ThreeIslandsScreen = {
  template: 'threeIslands',
  place: 'inbox',
  phonePane: 'centre',
  Centre: DmConversation,
  right: DmMembersIsland,
  rightLabel: 'Details',
  useTitle: useDmConversationTitle,
};

export default dmConversationScreen;
