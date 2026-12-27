import type { $Enums, Prisma } from '@prisma/client';
import type { CreateMessageSpanDto } from '../dto/create-message.dto';

/** Who is posting. */
export type PostAuthor =
  /** `sessionId`: of the request; an encrypted message needs it. */
  { userId: string; sessionId?: string } | { webhookId: string };

/** Where a message goes. */
export interface Place {
  channelId: string | null;
  directMessageGroupId: string | null;
  /** Set for a thread reply. */
  parent: { id: string; authorId: string | null } | null;
}

/** A message whose content the server can read, as it came in. */
export interface ReadableContent {
  kind: 'readable';
  spans: CreateMessageSpanDto[];
  attachments: string[];
  pendingAttachments?: number | null;
  replyToId?: string | null;
}

export type PostTarget =
  | { channelId: string }
  | { directMessageGroupId: string }
  | { parentMessageId: string };

/**
 * An encrypted message, as it came in. The server stores its bytes and reads
 * nothing in it: no text, files or mentions.
 */
export interface SealedContent {
  kind: 'sealed';
  bytes: Uint8Array;
  attachments: string[];
  pendingAttachments?: number | null;
  replyToId?: string | null;
}

export type PostContent = ReadableContent | SealedContent;

export interface MessagePost {
  to: PostTarget;
  by: PostAuthor;
  content: PostContent;
  clientNonce?: string | null;
  /** Default true. */
  linkPreviews?: boolean;
  /**
   * The sender named a channel and a DM group. Refused, but only after the
   * checks that come before it.
   */
  namesTwoTargets?: boolean;
}

/** A span as it is stored, apart from its position. */
export type PreparedSpan = Required<Omit<CreateMessageSpanDto, 'type'>> & {
  type: $Enums.SpanType;
};

export interface PreparedContent {
  spans: PreparedSpan[];
  searchText: string | undefined;
  /** File ids, each once. */
  attachments: string[];
}

/** Everything the insert writes for a new message. */
export type NewMessageRow = Omit<
  Prisma.MessageUncheckedCreateInput,
  'spans' | 'attachments'
> & {
  spans: CreateMessageSpanDto[];
  attachments: string[];
};
