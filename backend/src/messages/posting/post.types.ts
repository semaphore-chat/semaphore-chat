import type { $Enums, Prisma } from '@prisma/client';
import type { CreateMessageSpanDto } from '../dto/create-message.dto';

/** Who is posting. */
export type PostAuthor = { userId: string } | { webhookId: string };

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
