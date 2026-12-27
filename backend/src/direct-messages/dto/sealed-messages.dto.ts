import { ApiProperty, ApiPropertyOptional } from '@nestjs/swagger';

/** What the app's own search needs of one sealed message. */
export class SealedMessageDto {
  id: string;
  authorId: string | null;
  @ApiProperty({ type: String, format: 'date-time' })
  sentAt: string;
  @ApiProperty({ type: String, format: 'date-time', nullable: true })
  editedAt: string | null;
  /** The sealed message bytes, base64url without padding. */
  sealed: string;
  @ApiProperty({ type: 'integer' })
  revision: number;
  replyToId: string | null;
}

export class SealedMessagesPageDto {
  @ApiProperty({ type: [SealedMessageDto] })
  messages: SealedMessageDto[];
  /** Cursor for the next (older) page; pass it as `before`. */
  @ApiPropertyOptional({ type: String })
  continuationToken?: string;
}
