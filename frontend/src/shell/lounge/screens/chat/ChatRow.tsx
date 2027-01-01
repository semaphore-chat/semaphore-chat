/**
 * One message of the chat: the separators above it and a kit `MessageRow` with its words, quote,
 * files, reactions and replies count. `renderRow` unpacks the list core's context into the scalar props here, so
 * the `memo` skips every row whose message and place did not change (a focus move re-renders two rows).
 *
 * What the screen knows around every row (the reader, where links lead, the community's emoji, the visible
 * channels) comes from `ChatRowContext`, one value for the whole list.
 *
 * On a device that is not touch-first (PR 10e: wide, with a mouse) a row has the kit's hover and focus toolbar (Add
 * reaction, Reply, Reply in thread, More actions) and a reaction's tooltip says who reacted. Touch-first keeps the
 * long press and the Sheet.
 */
import { useVideoPoster } from '../../../../hooks/useVideoPoster';
import {
  createContext,
  memo,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type JSX,
  type KeyboardEvent,
  type ReactNode,
} from 'react';
import { useQuery } from '@tanstack/react-query';
import {
  AttachmentTile,
  Button,
  Composer,
  Icon,
  IconButton,
  LinkCard,
  ListSeparator,
  Text,
  MessageQuote,
  MessageRow,
  MessageText,
  ReactionChip,
  SeenLine,
  Stack,
  Tooltip,
  personColour,
  safeHref,
  useAnnounce,
  useRoleColour,
  useToasts,
  type MentionSegment,
  type MessageRowFocus,
  type OpenActionsRequest,
} from '../../../../kit';
import type { SeenBy } from '../../../../data/chat/seenBy';
import { useReactionPeople, type ReactionPerson } from '../../../../data/chat/useReactionPeople';
import * as words from '../../../../data/chat/encryptionWords';
import * as deviceWords from '../../../../data/e2eeDeviceWords';
import { stripBidiOverrides } from '../../../../utils/bidi';
import { unsentFor, type Unsent, type UnsentAction } from '../../../../data/chat/encryptionModel';
import { acceptRestarts } from '../../../../data/chat/dmSend';
import { retryWaiting } from '../../../../e2ee/chat/live';
import type { ChatView, DevicesOffer, E2eeSnapshot } from '../../../../e2ee/device';
import { userControllerGetUserByIdOptions } from '../../../../api-client/@tanstack/react-query.gen';
import { useAuthenticatedFile, useAuthenticatedImage } from '../../../../hooks/useAuthenticatedFile';
import { MAX_ORIGINAL_PREVIEW_BYTES } from '../../../../constants/messages';
import { useMessagePermissions } from '../../../../hooks/useMessagePermissions';
import { useAuthorColour } from '../../../../data/roleStyles';
import { useMessageActions } from '../../../../data/chat/useMessageActions';
import { rowOpen } from '../../../../e2ee/chat/rows';
import { shownReactions } from '../../../../e2ee/chat/reactions';
import { useReactionPress } from './useReactionPress';
import { isSealedFileId } from '../../../../e2ee/chat/files';
import { SealedAttachment } from './SealedAttachment';
import { toSegments, type ToSegmentsOptions } from '../../../../data/chat/toSegments';
import {
  sendFailureReason,
  shownAttachments,
  toAttachmentViews,
  toLinkCards,
  toQuoteView,
  toReactionViews,
  toRowView,
  type AttachmentView,
} from '../../../../data/chat/messageRowModel';
import { getMessageLoneGifUrl } from '../../../../data/chat/messageUtils';
import { useLoadRemoteContent } from '../../../../hooks/useLoadRemoteContent';
import { useChannelPermissions } from '../../../../hooks/useChannelPermissions';
import { useVideoUrl } from '../../../../hooks/useVideoUrl';
import { ensureFileReachable } from '../../../../utils/fileDownload';
import { logger } from '../../../../utils/logger';
import { attachmentAction, useAttachmentBusy, viewableImages, type AttachmentOpener } from '../../../../data/chat/useAttachmentOpener';
import { useIsEditing, type EditingStore } from '../../../../data/chat/editingStore';
import { usePendingUpload } from '../../../../hooks/usePendingUpload';
import { removeAttachment, retryAttachment, startAttachmentUploads } from '../../../../utils/attachmentSend';
import { sealedFileId } from '../../../../e2ee/chat/files';
import { formatFileSize } from '../../../../utils/format';
import { isOptimisticMessageId } from '../../../../utils/messageCacheUpdaters';
import type { PendingFile } from '../../../../utils/pendingUploadStore';
import type { Message } from '../../../../types/message.type';
import { formatDaySeparator } from '../../../../utils/messageTime';
import { createBoundedSet } from './boundedSet';

/** What the rows of an encrypted DM need of it. */
export interface RowEncryption {
  /** The other person's name. */
  name: string;
  view: ChatView | null;
  /** The device that is still being removed, by its name. */
  removing: string | null;
  /** `message`: the unsent one it was pressed under. */
  useDevices(offer: DevicesOffer, message?: string): void;
  startOver(): void;
  turnOn(): void;
  /** The device's own state: it says what an unsent message waits for. */
  phase: E2eeSnapshot['phase'];
  why: E2eeSnapshot['why'];
  note(title: string, lines: readonly string[]): void;
}

/** What every row of one list shares. */
export interface ChatRowShared {
  me: string;
  communityId: string;
  /** The channel is known to be a text channel: reactions may be toggled (otherwise they are read-only). */
  writable: boolean;
  /** The segments' lookups and links (`toSegments`). */
  segments: Omit<ToSegmentsOptions, 'me'>;
  /** Shows a message of this chat (a reply's original): the chat's path with `?highlight=`. */
  showMessage(messageId: string): void;
  /** Follows a channel mention (an app path). */
  openPath(path: string): void;
  openProfile?: (userId: string) => void;
  opener: AttachmentOpener;
  /**
   * The row asked for its actions (the row has focus by then). `anchor`: where a Menu opens when there is no point
   * (the toolbar's More); else the row.
   */
  openActions(message: Message, request: OpenActionsRequest, anchor?: HTMLElement | null): void;
  /** Not touch-first: rows have the hover toolbar and reactions say who reacted on hover. */
  pointerFirst: boolean;
  encryption?: RowEncryption;
  /** The toolbar's Reply (quote reply); undefined inside a thread. */
  reply?: (message: Message) => void;
  /** The toolbar's Add reaction: the emoji picker; focus returns to `returnTo`. */
  pickReaction(message: Message, returnTo: HTMLElement | null): void;
  /** A picture of the message was pressed: the full-size viewer, at that picture. */
  openViewer(message: Message, fileId: string): void;
  /** Who reacted to the message (a reaction's chip asked: that reaction first); focus returns to `returnTo`. */
  showReactions(message: Message, reactionKey?: string, returnTo?: HTMLElement | null): void;
  /** A DM's "Seen by" line was pressed: list everyone; focus returns to `returnTo`. */
  showSeenBy?: (returnTo: HTMLElement | null) => void;
  /** Which message is being edited in place. */
  editing: EditingStore;
  /** Sends a failed message again (the same row); settles on the server's answer. */
  retrySend(message: Message): Promise<void>;
  /** Drops a failed message (it was never sent). */
  removeFailed(message: Message): void;
  /**
   * Opens the message's thread; `opener` is where focus goes back when it closes. Undefined inside a thread (its
   * parent's count is the separator under it, not a button).
   */
  openThread?: (message: Message, opener: HTMLElement | null) => void;
}

export const ChatRowContext = createContext<ChatRowShared | null>(null);

function useShared(): ChatRowShared {
  const shared = useContext(ChatRowContext);
  if (shared === null) throw new Error('ChatRow needs a ChatRowContext');
  return shared;
}

/** The unread separator's tag. */
export const UNREAD_LABEL = 'New';

export interface ChatRowProps {
  message: Message;
  index: number;
  grouped: boolean;
  dayShownAbove: boolean;
  showDaySeparator: boolean;
  showUnreadDivider: boolean;
  isHighlighted: boolean;
  /** This is the message a DM's "Seen by" goes under. */
  seen?: SeenBy;
  tabStop: boolean;
  onRovingKeyDown: (event: KeyboardEvent<HTMLDivElement>, index: number) => void;
  onRovingFocus: (index: number) => void;
  /** Lines of an encrypted chat, between the day and this row, and under it. */
  above?: ReactNode;
  below?: ReactNode;
  /** Said after the day's name ("not encrypted"). */
  dayNote?: string;
  /** The loaded message an encrypted reply quotes. */
  quoted?: Message;
  /** It reads "Not encrypted". */
  unencrypted?: boolean;
  /** It reads "Sent from a removed device". */
  fromRemoved?: boolean;
  /** A later row says why both are unsent. */
  reasonBelow?: boolean;
}

/** Messages "Try again" was pressed for: they say "Still". */
const triedAgain = createBoundedSet<string>(200);

/** A message of an encrypted chat that isn't open here. Never an empty row. */
function NotOpen({ message, state }: { message: Message; state: 'waiting' | 'too_new' | 'damaged' }): JSX.Element {
  const shared = useShared();
  const [, setTries] = useState(0);
  if (state === 'waiting') {
    return (
      <Stack gap="xs">
        <Text tone="secondary">{words.ENCRYPTED_MESSAGE}</Text>
        <Text variant="meta" tone="secondary">
          {words.NOT_OPEN_YET}
        </Text>
      </Stack>
    );
  }
  if (state === 'too_new') {
    return (
      <Stack gap="xs" align="start">
        <Text tone="secondary">{words.UPDATE_TO_READ}</Text>
        <Button variant="soft" size="sm" onClick={() => window.location.reload()}>
          {words.RELOAD}
        </Button>
      </Stack>
    );
  }
  const name = shared.encryption?.name ?? 'them';
  return (
    <Stack gap="xs" align="start">
      <Text tone="secondary">{triedAgain.has(message.id) ? words.STILL_CANT_OPEN : words.CANT_OPEN}</Text>
      <Stack direction="row" gap="sm" wrap>
        <Button
          variant="soft"
          size="sm"
          onClick={() => {
            const dm = message.directMessageGroupId ?? undefined;
            void retryWaiting(dm, message.id).finally(() => {
              triedAgain.add(message.id);
              setTries((n) => n + 1);
            });
          }}
        >
          {words.TRY_AGAIN}
        </Button>
        <Button
          variant="text"
          size="sm"
          onClick={() => shared.encryption?.note(words.WHY_TITLE, [words.WHY_BODY, words.whyAsk(name)])}
        >
          {words.WHAT_HAPPENED}
        </Button>
      </Stack>
    </Stack>
  );
}

/** What a readable message or one of a removed device says of itself; pressing it says more. */
function Mark({ icon, label, detail }: { icon: 'LockOpen' | 'Info'; label: string; detail: string }): JSX.Element {
  const shared = useShared();
  return (
    <Button
      variant="text"
      size="sm"
      flush
      startIcon={<Icon name={icon} size="sm" />}
      onClick={() => shared.encryption?.note(label, [detail])}
    >
      {label}
    </Button>
  );
}

const ACTION_WORDS: Record<Exclude<UnsentAction, 'retry' | 'send'>, string> = {
  use_devices: words.USE_SERVER_DEVICES,
  turn_on: words.TURN_IT_ON,
  start_over: deviceWords.NO_DEVICES,
};

/** The ways out an unsent message of an encrypted chat has besides Retry and Delete. */
function UnsentActions({ unsent, nonce }: { unsent: Unsent; nonce?: string }): JSX.Element {
  const { encryption } = useShared();
  const press = (action: Exclude<UnsentAction, 'retry' | 'send'>) => {
    if (action === 'turn_on') encryption?.turnOn();
    else if (action === 'start_over') encryption?.startOver();
    else {
      const offer = encryption?.view?.offers?.find((one) => one.user === unsent.user);
      if (offer) encryption?.useDevices(offer, nonce);
    }
  };
  return (
    <>
      {unsent.actions.map((action) =>
        action === 'retry' || action === 'send' ? null : (
          <Button key={action} variant="soft" size="sm" onClick={() => press(action)}>
            {ACTION_WORDS[action]}
          </Button>
        ),
      )}
    </>
  );
}

/** "Ava, Ben, Cy and 2 more": the line's tooltip. */
function seenList(seen: SeenBy): string {
  const rest = seen.total - seen.readers.length;
  const names = seen.readers.map((reader) => reader.name).join(', ');
  return rest > 0 ? `${names} and ${rest} more` : names;
}

/**
 * A failed send's Retry and Delete (the list's one sender, `retryOptimisticMessage`). Every row calls it, so a row keeps
 * one component type from pending to failed to retrying to sent: Retry keeps keyboard focus while it is busy. While
 * the retry runs the row still shows as failed with Retry busy (the message itself is pending again); when it is
 * done and Retry goes away, focus that was on it goes to the row.
 */
function useFailedSend(message: Message, row: { current: HTMLDivElement | null }) {
  const { retrySend, removeFailed } = useShared();
  const retry = useCallback(() => retrySend(message), [retrySend, message]);
  const remove = useCallback(() => removeFailed(message), [removeFailed, message]);
  const [retrying, setRetrying] = useState(false);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const onRetry = useCallback(() => {
    setRetrying(true);
    void retry().finally(() => {
      if (!mounted.current) return;
      const hadFocus = row.current?.contains(document.activeElement) === true;
      setRetrying(false);
      if (hadFocus) {
        requestAnimationFrame(() => {
          const node = row.current;
          if (node !== null && !node.contains(document.activeElement)) node.focus({ preventScroll: true });
        });
      }
    });
  }, [retry, row]);
  const shown = message.sendStatus === 'failed' || retrying;
  return shown ? { onRetry, onDelete: remove, retrying } : undefined;
}

function useUserName(userId: string | null | undefined): { name?: string; avatarFileId?: string | null } {
  const { data } = useQuery({
    ...userControllerGetUserByIdOptions({ path: { id: userId ?? '' } }),
    enabled: !!userId,
  });
  return { name: data?.displayName || data?.username || undefined, avatarFileId: data?.avatarUrl ?? null };
}

function Quote({ replyTo, original }: { replyTo: NonNullable<Message['replyTo']>; original?: Message }): JSX.Element {
  const shared = useShared();
  const quote = toQuoteView(replyTo, original)!;
  const { name } = useUserName(quote.deleted ? null : quote.authorId);
  const colour = useRoleColour(useAuthorColour(shared.communityId, quote.deleted ? null : quote.authorId));
  return (
    <MessageQuote
      author={quote.webhookName ?? name ?? quote.authorId ?? (replyTo.sealed ? undefined : 'Unknown')}
      app={quote.app}
      authorColour={colour}
      line={quote.line}
      deleted={quote.deleted}
      onOpen={() => shared.showMessage(quote.id)}
    />
  );
}

function Attachment({ file, message, row }: { file: AttachmentView; message: Message; row: { current: HTMLDivElement | null } }): JSX.Element {
  const { opener, openViewer, pointerFirst } = useShared();
  if (isSealedFileId(file.id)) {
    return <SealedAttachment file={file} message={message} row={row} opener={opener} pointerFirst={pointerFirst} onView={() => openViewer(message, file.id)} />;
  }
  if (file.kind === 'video') return <VideoAttachment file={file} />;
  if (file.kind === 'audio') return <AudioAttachment file={file} />;
  return <FileAttachment file={file} message={message} />;
}

/** A picture (pressing it opens the viewer at it) or a file to download. */
function FileAttachment({ file, message }: { file: AttachmentView; message?: Message }): JSX.Element {
  const { opener, openViewer } = useShared();
  const busy = useAttachmentBusy(opener, file.id);
  // Only a raster picture the opener would show is drawn (its thumbnail, falling back to the file). Any other type,
  // an SVG or a "picture" whose type says otherwise, is a file tile: nothing fetched until pressed, then downloaded.
  const picture = file.kind === 'image' && attachmentAction(file.mimeType) === 'open';
  const { blobUrl, error } = useAuthenticatedFile(picture ? file.id : null, {
    fetchThumbnail: true,
    originalSize: file.size,
  });
  // A picture too large to stand in for its missing thumbnail is a file tile.
  const drawn = picture && !(error && file.size > MAX_ORIGINAL_PREVIEW_BYTES);
  return (
    <AttachmentTile
      kind={drawn ? 'image' : 'file'}
      name={file.name}
      detail={file.detail}
      src={blobUrl ?? undefined}
      width={file.width}
      height={file.height}
      busy={busy}
      onOpen={
        // Only a raster picture the opener would show opens the viewer; every other type is downloaded, as before.
        drawn && message !== undefined && viewableImages(message.attachments).some((a) => a.id === file.id)
          ? () => openViewer(message, file.id)
          : () => opener.open({ id: file.id, name: file.name, mimeType: file.mimeType, size: file.size })
      }
    />
  );
}

/**
 * A video: its still under Play; nothing is fetched until Play, then the address (the old row's `useVideoUrl`: the
 * file's own address, the session cookie goes with it) and the browser's player in the same box.
 */
function VideoAttachment({ file }: { file: AttachmentView }): JSX.Element {
  const [play, setPlay] = useState(false);
  const url = useVideoUrl(play ? file.id : null);
  const poster = useVideoPoster(file.id, file.hasThumbnail);
  return (
    <AttachmentTile
      kind="video"
      name={file.name}
      detail={file.detail}
      poster={poster}
      src={play ? (url ?? undefined) : undefined}
      width={file.width}
      height={file.height}
      busy={play && url === null}
      onOpen={() => setPlay(true)}
    />
  );
}

/**
 * An audio file: a row with Play; Play asks that the file is there, then the browser's player streams it from its own
 * address (as a video), never the whole file in memory.
 */
function AudioAttachment({ file }: { file: AttachmentView }): JSX.Element {
  const { opener } = useShared();
  const downloading = useAttachmentBusy(opener, file.id);
  const [state, setState] = useState<'idle' | 'asking' | 'ready' | 'failed'>('idle');
  const url = useVideoUrl(state === 'ready' ? file.id : null);
  const play = () => {
    setState('asking');
    ensureFileReachable(file.id).then(
      () => setState('ready'),
      (error: unknown) => {
        logger.warn('[chat] could not play a file', error);
        setState('failed');
      },
    );
  };
  // It could not be read: the same tile turns into the download (the opener reports a failure there); the button
  // stays the same element, so focus on it stays.
  if (state === 'failed') {
    return (
      <AttachmentTile
        kind="file"
        name={file.name}
        detail={file.detail}
        busy={downloading}
        onOpen={() => opener.open({ id: file.id, name: file.name, mimeType: file.mimeType, size: file.size })}
      />
    );
  }
  return (
    <AttachmentTile
      kind="audio"
      name={file.name}
      detail={file.detail}
      src={url ?? undefined}
      busy={state === 'asking'}
      onOpen={play}
      onPlayError={() =>
        ensureFileReachable(file.id).then(
          () => true,
          (error: unknown) => {
            logger.warn('[chat] could not go on playing a file', error);
            return false;
          },
        )
      }
      onLoadError={() => setState('failed')}
    />
  );
}

/** GIF addresses that failed to draw this session: their rows show the words and the card instead. */
const failedGifs = createBoundedSet<string>(200);

/** A lone GIF link, drawn as the GIF (the old row's embed). Pressing it opens the GIF in a new tab, as there. */
function GifAttachment({ url, onFailed }: { url: string; onFailed: () => void }): JSX.Element {
  return (
    <AttachmentTile
      kind="image"
      name="GIF"
      src={url}
      remote
      onLoadError={onFailed}
      onOpen={() => window.open(url, '_blank', 'noopener,noreferrer')}
    />
  );
}

function Reactions({ message, row }: { message: Message; row: { current: HTMLDivElement | null } }): JSX.Element | null {
  const shared = useShared();
  const announce = useAnnounce();
  const { canReact } = useMessagePermissions({ message, currentUserId: shared.me, communityId: shared.communityId });
  const react = useReactionPress(useMessageActions(message, shared.me).handleReactionClick);
  const all = shownReactions(message);
  const reactions = toReactionViews(all, shared.me, shared.segments);
  // No reaction is offered on a message that is not open here
  const open = rowOpen(message);
  if (reactions.length === 0) return null;
  return (
    <>
      {reactions.map((reaction) => {
        const chip = (
        <ReactionChip
          key={reaction.key}
          emoji={reaction.emoji}
          src={reaction.src}
          label={reaction.label}
          count={reaction.count}
          mine={reaction.mine}
          aria-disabled={!canReact || !shared.writable || !open}
          onUnavailablePress={() => announce(open ? "You can't react in this channel" : words.CANT_REACT)}
          onToggle={() => react(reaction.key)}
          onShowPeople={() => {
            // Focus comes back to the chip that asked when it had focus, else to the row (a touch long press focuses nothing).
            const active = document.activeElement;
            const returnTo = active instanceof HTMLElement && row.current?.contains(active) ? active : row.current;
            shared.showReactions(message, reaction.key, returnTo);
          }}
        />
        );
        if (!shared.pointerFirst) return chip;
        return (
          <WhoReacted key={reaction.key} userIds={all.find((r) => r.emoji === reaction.key)?.userIds} what={reaction.emoji} me={shared.me}>
            {chip}
          </WhoReacted>
        );
      })}
    </>
  );
}

const NO_IDS: string[] = [];

/** "you, aiko and 2 others reacted with 😂": the tooltip of a reaction (the names while they load are "…"). */
export function whoReactedText(people: readonly ReactionPerson[], more: number, what: string, me: string): string {
  const names = people.map((person) => (person.id === me ? 'you' : (person.name ?? '…')));
  if (more > 0) names.push(more === 1 ? '1 other' : `${more} others`);
  if (names.length === 0) return `Reacted with ${what}`;
  const list = names.length === 1 ? names[0] : `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;
  // Only the literal "you" starts a sentence; a first name keeps its own case.
  return `${names[0] === 'you' ? 'Y' : list[0]}${list.slice(1)} reacted with ${what}`;
}

/**
 * Who reacted, as the chip's tooltip (wide, with a mouse: a hover or keyboard focus). The names are asked for only
 * once the tooltip has opened (not on a pointer that merely passes, nor per chip of every row).
 */
function WhoReacted({
  userIds,
  what,
  me,
  children,
}: {
  userIds: string[] | undefined;
  what: string;
  me: string;
  children: JSX.Element;
}): JSX.Element {
  const [asked, setAsked] = useState(false);
  const { people, more } = useReactionPeople(asked ? userIds : NO_IDS);
  return (
    <Tooltip label={whoReactedText(people, more, what, me)} onOpen={() => setAsked(true)}>
      {children}
    </Tooltip>
  );
}

/**
 * The row's hover and focus toolbar (not touch-first): Add reaction, Reply and Reply in thread when they apply, and
 * More actions, which opens the actions Menu beside it (focus goes to the row first, so closing returns it there).
 */
function RowToolbar({ message, row }: { message: Message; row: { current: HTMLDivElement | null } }): JSX.Element {
  const shared = useShared();
  const { canReact } = useMessagePermissions({ message, currentUserId: shared.me, communityId: shared.communityId });
  const more = useRef<HTMLButtonElement>(null);
  const { reply, openThread, openActions, pickReaction } = shared;
  return (
    <>
      {canReact && rowOpen(message) && <IconButton icon="SmilePlus" size="sm" variant="ghost" label="Add reaction" onClick={() => pickReaction(message, row.current)} />}
      {reply !== undefined && rowOpen(message) && <IconButton icon="Reply" size="sm" variant="ghost" label="Reply" onClick={() => reply(message)} />}
      {openThread !== undefined && rowOpen(message) && (
        <IconButton icon="MessageSquare" size="sm" variant="ghost" label="Reply in thread" onClick={() => openThread(message, row.current)} />
      )}
      <IconButton
        ref={more}
        icon="Ellipsis"
        size="sm"
        variant="ghost"
        label="More actions"
        aria-haspopup="menu"
        onClick={() => {
          row.current?.focus({ preventScroll: true });
          openActions(message, { via: 'keyboard' }, more.current);
        }}
      />
    </>
  );
}

/** What an uploading file's tile says under its name (as the old chat's `PendingAttachments`). */
function uploadDetail(file: PendingFile, sendFailed: boolean): string {
  switch (file.status) {
    case 'waiting':
      return sendFailed ? "Not uploaded: the message wasn't sent" : 'Waiting to upload…';
    case 'encrypting':
      return words.ENCRYPTING;
    case 'ready':
      return sendFailed ? 'Not sent' : words.WAITING_TO_SEND;
    case 'attaching':
      return 'Finishing…';
    default:
      if (file.progress >= 1) return 'Finishing…';
      return `${formatFileSize(file.size * file.progress)} of ${formatFileSize(file.size)}`;
  }
}

/** No bar for a file that is not going up: failed, being encrypted, or of an encrypted message that was not sent. */
function uploadProgress(file: PendingFile, notSent: boolean): number | undefined {
  if (file.status === 'failed' || file.status === 'encrypting') return undefined;
  if (notSent && (file.status === 'waiting' || file.status === 'ready')) return undefined;
  return file.status === 'attaching' ? 100 : Math.round(file.progress * 100);
}

function uploadError(file: PendingFile): string {
  if (file.errorKind && file.error) return file.error;
  return file.error ? `Upload failed: ${file.error}` : 'Upload failed';
}

/** The files the reader's own message is still uploading: progress, and Retry or Remove when one failed. */
export function Uploads({ message }: { message: Message }): JSX.Element | null {
  const entry = usePendingUpload(message);
  const isServerMessage = !message.sendStatus && !isOptimisticMessageId(message.id);
  // The message became real without its uploads hearing about it (a late echo): start them now (as the old chat).
  useEffect(() => {
    if (entry && !entry.messageId && isServerMessage) {
      startAttachmentUploads(entry.clientId, message.id, !!message.sealed || !!message.sealedState);
    }
  }, [entry, isServerMessage, message.id, message.sealed, message.sealedState]);
  if (!entry) return null;
  const attached = new Set((message.attachments ?? []).map((a) => a.id));
  const shown = (fileId: string) => attached.has(fileId) || attached.has(sealedFileId(message.id, fileId));
  const files = entry.files.filter((f) => f.status !== 'done' && !(f.fileId && shown(f.fileId)));
  if (files.length === 0) return null;
  const sendFailed = message.sendStatus === 'failed';
  return (
    <>
      {files.map((file) => (
        <AttachmentTile
          key={file.localId}
          kind="file"
          name={file.name}
          detail={uploadDetail(file, sendFailed)}
          src={file.previewUrl && file.mimeType.startsWith('image/') ? file.previewUrl : undefined}
          progress={uploadProgress(file, sendFailed && !!entry.sealed)}
          error={file.status === 'failed' ? uploadError(file) : undefined}
          onRetry={
            file.status === 'failed' && file.errorKind !== 'gone'
              ? () => void retryAttachment(entry.clientId, file.localId)
              : undefined
          }
          // Only where `removeAttachment` acts.
          onRemove={
            file.status === 'failed' ||
            file.status === 'uploading' ||
            (entry.sealed && file.status !== 'attaching')
              ? () => void removeAttachment(entry.clientId, file.localId)
              : undefined
          }
        />
      ))}
    </>
  );
}


/** Another of my devices saved an edit first. `stored` is what it says now; null where that isn't open here. */
export function EditConflict({
  stored,
  saving,
  onKeep,
  onSave,
}: {
  stored: string | null;
  saving: boolean;
  onKeep(): void;
  onSave(): void;
}): JSX.Element {
  return (
    <Stack gap="xs" align="start">
      <Text variant="bodyStrong">{words.EDITED_ELSEWHERE}</Text>
      {stored === null ? (
        <Text variant="meta" tone="secondary">
          {words.NEW_TEXT_NOT_OPEN}
        </Text>
      ) : (
        <>
          <Text variant="meta" tone="secondary">
            {words.IT_NOW_SAYS}
          </Text>
          <Text>{stripBidiOverrides(stored)}</Text>
        </>
      )}
      <Stack direction="row" gap="sm" wrap>
        <Button variant="soft" size="sm" onClick={onKeep}>
          {stored === null ? words.CANCEL : words.KEEP_THAT}
        </Button>
        {stored !== null && (
          <Button variant="primary" size="sm" loading={saving} onClick={onSave}>
            {words.SAVE_MINE}
          </Button>
        )}
      </Stack>
    </Stack>
  );
}
/**
 * The message's words, edited in place (the old chat's phone behaviour): the kit composer inline, in save mode,
 * on the shared edit state. Enter saves (also on touch, as the old chat's phone edit), Shift+Enter starts a line,
 * Escape leaves it unchanged. A small line under the field says so, Discord's "escape to cancel • enter to save",
 * and its words "cancel" and "save" are the buttons, in place of a Save button. When the edit ends, focus goes back
 * to the row.
 */
function InlineEdit({ message, row }: { message: Message; row: { current: HTMLDivElement | null } }): JSX.Element {
  const shared = useShared();
  const { isEditing, editText, setEditText, handleEditClick, handleEditSave, handleEditCancel, editLength, editError, editTooLong, editConflict } =
    useMessageActions(message, shared.me);
  const field = useRef<HTMLTextAreaElement>(null);
  const toasts = useToasts();
  // A refused save keeps the edit open with its text; the server's reason shows as a toast.
  useEffect(() => {
    if (editError !== null) toasts.show({ tone: 'danger', message: editError });
  }, [editError, toasts]);
  const [started, setStarted] = useState(false);
  const [saving, setSaving] = useState(false);
  const { editing } = shared;
  useEffect(() => {
    handleEditClick();
    // The row came back into the list mid-edit: what the reader had typed, not the original.
    const draft = editing.draft(message.id);
    if (draft !== null) setEditText(draft);
    setStarted(true);
    // The field takes focus once the actions sheet has given it back to the row, and only when the edit starts.
    const frame = requestAnimationFrame(() => {
      const input = field.current;
      if (input === null || !editing.claimFocus(message.id)) return;
      input.focus({ preventScroll: true });
      input.setSelectionRange(input.value.length, input.value.length);
    });
    return () => cancelAnimationFrame(frame);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once, when the editor mounts
  }, []);
  useEffect(() => {
    if (started && !isEditing) {
      editing.stop(message.id);
      requestAnimationFrame(() => row.current?.focus({ preventScroll: true }));
    }
  }, [started, isEditing, editing, message.id, row]);
  const save = () => {
    setSaving(true);
    void handleEditSave().finally(() => setSaving(false));
  };
  const editField = (
    <Composer
      ref={field}
      inline
      mode="save"
      label="Edit message"
      value={editText}
      onChange={(text) => {
        setEditText(text);
        editing.setDraft(message.id, text);
      }}
      sending={saving}
      onCancel={handleEditCancel}
      canSend={
        (editText.trim() !== '' || message.attachments.length > 0) &&
        !editLength.over &&
        !editTooLong &&
        editConflict?.stored !== null
      }
      counter={editLength.counter}
      onSubmit={save}
      onKeyDown={(event) => {
        if (event.key === 'Escape') {
          event.preventDefault();
          handleEditCancel();
        }
      }}
    />
  );
  // Always the field's parent: a line appearing under it must not mount it anew
  return (
    <Stack gap="xs">
      {editField}
      {editTooLong && (
        <Text variant="small" tone="danger">
          {editTooLong}
        </Text>
      )}
      {editConflict && (
        <EditConflict stored={editConflict.stored} saving={saving} onKeep={handleEditCancel} onSave={save} />
      )}
    </Stack>
  );
}

/**
 * A failed send's reason: a time-out the reader is under, from the channel's capabilities (as the old row), else the
 * server's words. Only a failed row asks for the capabilities.
 */
function useFailedReason(message: Message, communityId: string, serverReason: string | undefined): string | undefined {
  const failed = message.sendStatus === 'failed';
  const { timedOutUntil } = useChannelPermissions(failed && message.channelId ? communityId : undefined, message.channelId ?? undefined);
  return failed ? sendFailureReason(serverReason, timedOutUntil) : serverReason;
}

export function repliesText(count: number): string {
  return count === 1 ? '1 reply' : `${count} replies`;
}

/** The row's "3 replies": a button that opens the thread (focus comes back to it when the thread closes). */
function RepliesButton({ message, open }: { message: Message; open: (message: Message, opener: HTMLElement | null) => void }): JSX.Element {
  const button = useRef<HTMLButtonElement>(null);
  return (
    <Button
      ref={button}
      variant="text"
      size="sm"
      startIcon={<Icon name="MessageSquare" size="sm" />}
      aria-label={`${repliesText(message.replyCount)}, open the thread`}
      onClick={() => open(message, button.current)}
    >
      {repliesText(message.replyCount)}
    </Button>
  );
}

function ChatRowBody({
  message,
  index,
  grouped,
  dayShownAbove,
  showDaySeparator,
  showUnreadDivider,
  isHighlighted,
  seen,
  tabStop,
  onRovingKeyDown,
  onRovingFocus,
  above,
  below,
  dayNote,
  quoted,
  unencrypted,
  fromRemoved,
  reasonBelow,
}: ChatRowProps): JSX.Element {
  const shared = useShared();
  const rowRef = useRef<HTMLDivElement>(null);
  const failed = useFailedSend(message, rowRef);
  const isEditing = useIsEditing(shared.editing, message.id);
  const pendingUpload = usePendingUpload(message);
  const isWebhook = !!message.webhook;
  const author = useUserName(isWebhook ? null : message.authorId);
  const { blobUrl: avatar } = useAuthenticatedImage(isWebhook ? null : author.avatarFileId);
  const authorColour = useRoleColour(useAuthorColour(shared.communityId, isWebhook ? null : message.authorId));
  const view = toRowView(message, { author, me: shared.me, dayShownAbove });
  const segments = useMemo(
    () => toSegments(message.spans, { ...shared.segments, me: shared.me }),
    [message.spans, shared.segments, shared.me],
  );
  const { openProfile, openPath } = shared;
  const onMention = useCallback(
    (mention: MentionSegment) => {
      if (mention.kind === 'user' && mention.id) openProfile?.(mention.id);
      else if (mention.href) openPath(mention.href.replace(/^#/, ''));
    },
    [openProfile, openPath],
  );
  const focus = useMemo<MessageRowFocus>(
    () => ({
      tabStop,
      onKeyDown: (event) => onRovingKeyDown(event as KeyboardEvent<HTMLDivElement>, index),
      onFocus: () => onRovingFocus(index),
    }),
    [tabStop, onRovingKeyDown, onRovingFocus, index],
  );
  const files = toAttachmentViews(shownAttachments(message));
  // A lone GIF link is drawn as the GIF, without its words or a preview card; one that fails falls back to both.
  // A failure is remembered by address for the session, so a row the list remounts does not retry it (and jump).
  const [, setGifFailures] = useState(0);
  const onGifFailed = useCallback((url: string) => {
    failedGifs.add(url);
    setGifFailures((n) => n + 1);
  }, []);
  // "Load pictures and previews from other sites" off: the GIF stays its link, the cards keep only their words and a
  // webhook keeps its initial (none of those pictures is fetched).
  const loadRemote = useLoadRemoteContent();
  const lone = isEditing || !loadRemote ? null : getMessageLoneGifUrl(message);
  // The kit's link check too (no user name or password in the address: its words are hidden, so nobody would see it).
  const checkedGif = lone === null ? null : safeHref(lone);
  const gifUrl = checkedGif === null || failedGifs.has(checkedGif) ? null : checkedGif;
  const cards = gifUrl === null ? toLinkCards(message.linkPreviews, { pictures: loadRemote }) : [];
  const serverReason = useFailedReason(message, shared.communityId, view.failedReason);
  const unsent =
    failed && message.sendBlocked && shared.encryption
      ? unsentFor(message.sendBlocked, { me: shared.me, ...shared.encryption })
      : null;
  const failedReason = unsent ? (reasonBelow ? undefined : unsent.text) : serverReason;
  const send = unsent?.actions.includes('send');
  const mayRetry = !unsent || send || unsent.actions.includes('retry');
  const onRetry = failed?.onRetry;
  const onSendAnew = useCallback(() => {
    if (send && message.clientNonce && unsent?.user !== undefined && unsent.count !== undefined) {
      acceptRestarts(message.clientNonce, unsent.user, unsent.count);
    }
    onRetry?.();
  }, [send, message.clientNonce, unsent?.user, unsent?.count, onRetry]);
  const authorId = message.authorId;
  const { openActions } = shared;
  const onOpenActions = useCallback(
    (request: OpenActionsRequest) => {
      // The row holds focus while its actions are open, so closing them brings focus back here.
      rowRef.current?.focus({ preventScroll: true });
      openActions(message, request, rowRef.current);
    },
    [openActions, message],
  );

  const marks = [
    unencrypted && <Mark key="plain" icon="LockOpen" label={words.NOT_ENCRYPTED} detail={words.NOT_ENCRYPTED_DETAIL} />,
    fromRemoved && (
      <Mark
        key="removed"
        icon="Info"
        label={words.REMOVED_DEVICE}
        detail={words.removedDeviceDetail(message.authorId === shared.me ? null : (shared.encryption?.name ?? view.author))}
      />
    ),
  ].filter(Boolean);
  const replies = message.replyCount > 0 && shared.openThread !== undefined && !view.optimistic;

  // Inside a thread the parent's count is the separator under it; a pending or failed row has no thread
  const last = replies ? (
    <RepliesButton message={message} open={shared.openThread!} />
  ) : seen !== undefined ? (
    <SeenLine
      names={seen.names}
      more={seen.more}
      // One reader: the line already says all there is
      {...(seen.total > 1 ? { tip: seenList(seen), onShow: () => shared.showSeenBy?.(rowRef.current) } : {})}
    />
  ) : undefined;

  return (
    <>
      {showDaySeparator && (
        <ListSeparator
          variant="day"
          label={dayNote ? `${formatDaySeparator(message.sentAt)} · ${dayNote}` : formatDaySeparator(message.sentAt)}
        />
      )}
      {above}
      {showUnreadDivider && <ListSeparator variant="unread" label={UNREAD_LABEL} />}
      <MessageRow
        author={view.author}
        tag={isWebhook ? 'APP' : undefined}
        authorColour={authorColour}
        avatarSrc={(loadRemote ? view.webhookAvatar : undefined) ?? avatar ?? undefined}
        // A person's colour from their id; a webhook keeps the neutral fill.
        avatarColour={isWebhook ? undefined : personColour(authorId)}
        time={view.time}
        dateTime={view.dateTime}
        timeLabel={view.timeLabel}
        continued={grouped && !above}
        mentioned={view.mentioned}
        highlighted={isHighlighted}
        state={failed?.retrying ? 'failed' : view.state}
        failedReason={failedReason}
        edited={view.edited}
        pinned={view.pinned}
        quote={message.replyTo ? <Quote replyTo={message.replyTo} original={quoted} /> : undefined}
        body={
          isEditing ? (
            <InlineEdit message={message} row={rowRef} />
          ) : message.sealedState && message.sealedState.state !== 'open' ? (
            <NotOpen message={message} state={message.sealedState.state} />
          ) : gifUrl !== null ? undefined : segments.length > 0 ? (
            <MessageText segments={segments} onMention={onMention} />
          ) : undefined
        }
        attachments={
          files.length > 0 || pendingUpload !== undefined || gifUrl !== null || cards.length > 0 ? (
            <Stack gap="sm" align="start">
              {gifUrl !== null && <GifAttachment url={gifUrl} onFailed={() => onGifFailed(gifUrl)} />}
              {files.map((file) => (
                <Attachment key={file.id} file={file} message={message} row={rowRef} />
              ))}
              <Uploads message={message} />
              {cards.map((card, i) => (
                <LinkCard key={`${i}:${card.href}`} {...card} />
              ))}
            </Stack>
          ) : undefined
        }
        reactions={!view.optimistic && shownReactions(message).length > 0 ? <Reactions message={message} row={rowRef} /> : undefined}
        footer={
          // Only marks need a column: alone, the line stands in the slot itself and the row keeps its height
          marks.length > 0 ? (
            <Stack gap="xs" align="start">
              {marks}
              {last}
            </Stack>
          ) : (
            last
          )
        }
        onOpenAuthor={view.hasProfile && openProfile && authorId ? () => openProfile(authorId) : undefined}
        actions={
          shared.pointerFirst && shared.writable && !view.optimistic && !isEditing && !message.deletedAt ? (
            <RowToolbar message={message} row={rowRef} />
          ) : undefined
        }
        onOpenActions={isEditing ? undefined : onOpenActions}
        onRetry={failed && mayRetry ? onSendAnew : undefined}
        retryLabel={unsent ? (send ? words.SEND : words.TRY_AGAIN) : undefined}
        // Under a message of an encrypted chat the ways out are all filled buttons
        retryVariant={message.sendBlocked ? 'soft' : undefined}
        failedTone={unsent?.quiet ? 'muted' : undefined}
        failedActions={unsent ? <UnsentActions unsent={unsent} nonce={message.clientNonce ?? undefined} /> : undefined}
        onDelete={failed?.onDelete}
        retrying={failed?.retrying}
        focus={focus}
        ref={rowRef}
      />
      {below}
    </>
  );
}

export const ChatRow = memo(ChatRowBody);
