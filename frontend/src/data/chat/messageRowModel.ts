/**
 * Pure mappers from a message (and what the screen knows around it) to what the kit's chat pieces draw: the row's
 * header and state (`MessageRow`), its reactions (`ReactionChip`), its reply quote (`MessageQuote`) and its files
 * (`AttachmentTile`). No React, no data fetching: a native shell can mirror them.
 */
import { isSealedFileId, sealedFileId } from '../../e2ee/chat/files';
import { spansToText } from '../../utils/mentionParser';
import { stripBidiOverrides } from '../../utils/bidi';
import type { LinkPreview, Message } from '../../types/message.type';
import { SpanType } from '../../types/message.type';
import { formatClockTime, formatFullTimestamp, formatMessageTime } from '../../utils/messageTime';
import { formatFileSize } from '../../utils/format';
import { isOptimisticMessageId } from '../../utils/messageCacheUpdaters';
import { isUserMentioned } from './messageUtils';
import { ATTACHMENT, ENCRYPTED_MESSAGE } from './encryptionWords';

/** The author as the row names them. */
export interface RowAuthor {
  /** A display name, else the username. */
  name?: string | null;
  avatarFileId?: string | null;
}

/** What a `MessageRow` shows, minus its slots. */
export interface RowView {
  author: string;
  /** The author can open a profile (a real user, not a webhook or a deleted account). */
  hasProfile: boolean;
  /** A webhook's own picture (an address), when the message came from one. */
  webhookAvatar?: string;
  time: string;
  dateTime: string;
  timeLabel: string;
  mentioned: boolean;
  edited: boolean;
  pinned: boolean;
  state: 'sent' | 'pending' | 'failed';
  failedReason?: string;
  /** Not confirmed by the server yet: it cannot be reacted to or replied to. */
  optimistic: boolean;
}

export interface RowViewContext {
  author?: RowAuthor;
  /** The reader's user id. */
  me?: string;
  /** A day separator above already names the day: the time alone ("4:12 PM"), not "Yesterday 4:12 PM". */
  dayShownAbove: boolean;
  now?: Date;
}

/** The name the old row shows for a message whose author account is gone. */
export const DELETED_USER = 'Deleted user';

export function toRowView(message: Message, { author, me, dayShownAbove, now }: RowViewContext): RowView {
  const webhook = message.webhook;
  const name = webhook
    ? webhook.name
    : message.authorId
      ? author?.name || message.authorId
      : DELETED_USER;
  const state = message.sendStatus ?? 'sent';
  return {
    author: name,
    hasProfile: !webhook && !!message.authorId,
    ...(webhook?.avatarUrl ? { webhookAvatar: webhook.avatarUrl } : {}),
    time: dayShownAbove ? formatClockTime(message.sentAt) : formatMessageTime(message.sentAt, now),
    dateTime: new Date(message.sentAt).toISOString(),
    timeLabel: formatFullTimestamp(message.sentAt),
    mentioned: isUserMentioned(message, me),
    edited: !!message.editedAt,
    pinned: !!message.pinned,
    state,
    ...(state === 'failed' && message.sendError ? { failedReason: message.sendError } : {}),
    optimistic: message.sendStatus !== undefined || isOptimisticMessageId(message.id),
  };
}

/**
 * Why a failed send failed, in words (as the old row's Retry line). A send that raced a timeout comes back as a
 * plain refusal, so a time-out the reader is under (from the channel's capabilities, the same the composer's
 * countdown uses) wins over the server's message. `undefined` when there is nothing to say: the caller's default
 * ("Failed to send", "Not sent").
 */
export function sendFailureReason(sendError: string | null | undefined, timedOutUntil: Date | undefined): string | undefined {
  if (timedOutUntil) return `Timed out until ${formatClockTime(timedOutUntil)}`;
  return sendError ?? undefined;
}

/** A reaction as a chip draws it. */
export interface ReactionView {
  /** The stored reaction (`😂`, or `custom:<emoji id>`): what a toggle sends back. */
  key: string;
  /** What is drawn: the emoji itself, a custom emoji's `:name:` (its image's fallback), or a neutral placeholder. */
  emoji: string;
  /** A custom emoji's image. */
  src?: string;
  /** The words a screen reader says for the emoji. For a custom emoji its name. */
  label: string;
  count: number;
  mine: boolean;
}

/** The stored prefix of a community (custom) emoji reaction: `custom:{emojiId}` (as the old chips). */
export const CUSTOM_REACTION_PREFIX = 'custom:';
/** What an unknown or deleted custom emoji draws (as the old chips). */
export const UNKNOWN_CUSTOM_EMOJI = '❓';

export interface ReactionContext {
  emojiById?: ReadonlyMap<string, { name: string; fileId: string }>;
  fileUrl?: (fileId: string) => string | null;
}

/** The reactions with at least one person, in their order; custom emoji resolved through the community's. */
export function toReactionViews(
  reactions: Message['reactions'],
  me: string | undefined,
  { emojiById, fileUrl }: ReactionContext = {},
): ReactionView[] {
  return (reactions ?? [])
    .filter((r) => (r.userIds?.length ?? 0) > 0)
    .map((r) => {
      const base = { key: r.emoji, count: r.userIds.length, mine: me !== undefined && r.userIds.includes(me) };
      if (!r.emoji.startsWith(CUSTOM_REACTION_PREFIX)) return { ...base, emoji: r.emoji, label: r.emoji };
      const custom = emojiById?.get(r.emoji.slice(CUSTOM_REACTION_PREFIX.length));
      if (!custom) return { ...base, emoji: UNKNOWN_CUSTOM_EMOJI, label: 'Custom emoji' };
      const src = fileUrl?.(custom.fileId) ?? undefined;
      return { ...base, emoji: `:${custom.name}:`, label: custom.name, ...(src ? { src } : {}) };
    });
}

/** A reply's quote. */
export interface QuoteView {
  id: string;
  authorId: string | null;
  /** The webhook's name, for a quoted webhook post (it has no author). */
  webhookName: string | null;
  /** A webhook's post: marked as an app wherever it is quoted. */
  app: boolean;
  /** The first plain text of the original, or "Message" (as the old quote). */
  line: string;
  deleted: boolean;
}

/** The first line of a replied-to message's text, as the composer's reply banner shows it (no bidi overrides). */
export function replyBannerLine(spans: Message['spans']): string {
  return stripBidiOverrides(spansToText(spans).split('\n')[0]);
}

export function toQuoteView(replyTo: Message['replyTo'], original?: Message): QuoteView | null {
  if (!replyTo) return null;
  if (replyTo.sealed) {
    // Of an encrypted message only the original this tab has opened says anything
    const open = !!original && (!original.sealedState || original.sealedState.state === 'open');
    const words = open ? original.spans.find((s) => s.type === SpanType.PLAINTEXT)?.text : ENCRYPTED_MESSAGE;
    return {
      id: replyTo.id,
      authorId: original?.authorId ?? null,
      webhookName: null,
      app: false,
      line: stripBidiOverrides(words ?? '') || (open && original.attachments.length > 0 ? ATTACHMENT : 'Message'),
      deleted: !!original?.deletedAt,
    };
  }
  const deleted = !!replyTo.deletedAt;
  const line = stripBidiOverrides(replyTo.spans.find((s) => s.type === SpanType.PLAINTEXT)?.text ?? '') || 'Message';
  const webhookName = stripBidiOverrides(replyTo.webhook?.name ?? '') || null;
  return { id: replyTo.id, authorId: replyTo.authorId, webhookName, app: !!replyTo.webhook, line, deleted };
}

/** What a file is to the reader, from its type (as the old attachment preview): drawn, played, or downloaded. */
export type MediaType = 'image' | 'video' | 'audio' | 'other';

export function attachmentMediaType(mimeType?: string | null): MediaType {
  if (!mimeType) return 'other';
  const lower = mimeType.toLowerCase();
  if (lower.startsWith('image/')) return 'image';
  if (lower.startsWith('video/')) return 'video';
  if (lower.startsWith('audio/')) return 'audio';
  return 'other';
}

/** The pictures of a message the full-size viewer steps through, in their order (as the old lightbox). */
export function viewerImages<T extends { mimeType?: string | null }>(attachments: readonly T[] | null | undefined): T[] {
  return (attachments ?? []).filter((a) => attachmentMediaType(a.mimeType) === 'image');
}

/** A file of a message, as a tile draws it. */
export interface AttachmentView {
  id: string;
  /** Images are drawn, video and audio play in place (as the old row's players), everything else is a file row. */
  kind: 'image' | 'video' | 'audio' | 'file';
  name: string;
  /** The type the server reported: decides whether pressing it opens or downloads it. */
  mimeType: string;
  detail: string;
  /** Bytes. */
  size: number;
  width: number | null;
  height: number | null;
  /** The server made a still of it (a video's poster). */
  hasThumbnail: boolean;
}

function attachmentKind(a: Message['attachments'][number]): AttachmentView['kind'] {
  if (a.fileType === 'IMAGE') return 'image';
  const media = attachmentMediaType(a.mimeType);
  return media === 'video' || media === 'audio' ? media : 'file';
}

/**
 * The files of a row. A file of an encrypted message (`sealed:…`) counts only on the open row of that very message;
 * anywhere else such an id is no file.
 */
export function shownAttachments(message: Message): Message['attachments'] {
  const own = message.sealedState?.state === 'open' ? sealedFileId(message.id, '') : null;
  return message.attachments.filter((file) => !isSealedFileId(file.id) || (own !== null && file.id.startsWith(own)));
}

export function toAttachmentViews(attachments: Message['attachments']): AttachmentView[] {
  return (attachments ?? []).map((a) => ({
    id: a.id,
    kind: attachmentKind(a),
    name: a.filename,
    mimeType: a.mimeType ?? '',
    detail: formatFileSize(a.size),
    size: a.size,
    width: a.width ?? null,
    height: a.height ?? null,
    hasThumbnail: !!a.hasThumbnail,
  }));
}

/** A link preview as a card draws it. The addresses come from the server's preview of a link someone sent. */
export interface LinkCardView {
  href: string;
  title?: string;
  /** The site's name, else the link's host, with the author when known ("Example · Aiko"), as the old card. */
  site: string;
  description?: string;
  /** The page's banner picture (a third-party address). */
  imageSrc?: string;
  /** The site's icon (a third-party address). */
  iconSrc?: string;
}

/** The line a preview card names its site with (as the old card). */
export function linkPreviewSite(preview: Pick<LinkPreview, 'url' | 'siteName' | 'authorName'>): string {
  let host: string;
  try {
    host = new URL(preview.url).hostname;
  } catch {
    host = preview.url;
  }
  const site = preview.siteName || host;
  return preview.authorName ? `${site} · ${preview.authorName}` : site;
}

/**
 * The message's link cards. `pictures: false` ("Load pictures and previews from other sites" off) leaves out the
 * page's picture and site icon, both from another site: the card keeps its words and shows the generic link icon.
 */
export function toLinkCards(
  previews: readonly LinkPreview[] | null | undefined,
  { pictures = true }: { pictures?: boolean } = {},
): LinkCardView[] {
  return (previews ?? []).map((p) => ({
    href: p.url,
    site: linkPreviewSite(p),
    ...(p.title ? { title: p.title } : {}),
    ...(p.description ? { description: p.description } : {}),
    ...(pictures && p.imageUrl ? { imageSrc: p.imageUrl } : {}),
    ...(pictures && p.faviconUrl ? { iconSrc: p.faviconUrl } : {}),
  }));
}
