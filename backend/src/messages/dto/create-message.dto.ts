import { $Enums } from '@prisma/client';
import { Exclude, Type } from 'class-transformer';
import {
  ArrayMaxSize,
  IsEnum,
  IsIn,
  IsString,
  IsOptional,
  IsArray,
  IsInt,
  IsUUID,
  IsBoolean,
  MaxLength,
  Min,
  ValidateIf,
  ValidateNested,
} from 'class-validator';
import {
  ApiHideProperty,
  ApiProperty,
  ApiPropertyOptional,
} from '@nestjs/swagger';
import {
  MAX_MESSAGE_SPANS,
  SPECIAL_MENTION_KINDS,
} from '@semaphore-chat/shared';
import { MAX_SEALED_MESSAGE_CHARS } from '../sealed.constants';
import { SpanTypeValues } from '@/common/enums/swagger-enums';
import { ArrayMinLength } from '../../decorators/array-min-length.decorator';

/**
 * One span of a message, as a client sends it. Spans are validated and
 * whitelisted (`@ValidateNested` on the parent), so a client can only set these
 * fields: everything else about a span is the server's.
 */
export class CreateMessageSpanDto {
  @ApiProperty({ enum: SpanTypeValues, enumName: 'SpanType' })
  @IsEnum($Enums.SpanType)
  type: $Enums.SpanType;

  @ApiPropertyOptional({ type: String, nullable: true })
  @IsOptional()
  @IsString()
  text?: string | null;

  @ApiPropertyOptional({ type: String, nullable: true })
  @IsOptional()
  @IsUUID()
  userId?: string | null;

  /** For SPECIAL_MENTION: the known @here / @channel kinds only. */
  @ApiPropertyOptional({
    type: String,
    nullable: true,
    enum: SPECIAL_MENTION_KINDS,
  })
  @IsOptional()
  @IsString()
  @IsIn(SPECIAL_MENTION_KINDS)
  specialKind?: string | null;

  @ApiPropertyOptional({ type: String, nullable: true })
  @IsOptional()
  @IsUUID()
  communityId?: string | null;

  /** For CHANNEL_MENTION (text is ignored and stored as null). */
  @ApiProperty({ type: String, required: false, nullable: true })
  @IsOptional()
  @IsUUID()
  channelId?: string | null;

  @ApiPropertyOptional({ type: String, nullable: true })
  @IsOptional()
  @IsUUID()
  aliasId?: string | null;

  @ApiPropertyOptional({ type: String, nullable: true })
  @IsOptional()
  @IsUUID()
  emojiId?: string | null;

  // Composable inline-formatting flags (optional, PLAINTEXT spans).
  @IsOptional()
  @IsBoolean()
  bold?: boolean | null;

  @IsOptional()
  @IsBoolean()
  italic?: boolean | null;

  @IsOptional()
  @IsBoolean()
  strikethrough?: boolean | null;

  @IsOptional()
  @IsBoolean()
  code?: boolean | null;
}

export class CreateMessageDto {
  @ApiHideProperty()
  @Exclude()
  id: string;

  @IsOptional()
  @IsString()
  @IsUUID()
  @ApiPropertyOptional({ type: String, format: 'uuid', nullable: true })
  channelId: string | null;

  @IsOptional()
  @IsString()
  @IsUUID()
  @ApiPropertyOptional({ type: String, format: 'uuid', nullable: true })
  directMessageGroupId: string | null;

  @ApiHideProperty()
  @Exclude()
  authorId: string;

  @ApiHideProperty()
  @Exclude()
  sentAt: Date;

  @ApiHideProperty()
  @Exclude()
  editedAt: Date | null;

  @ApiHideProperty()
  @Exclude()
  deletedAt: Date | null;

  /** Empty, with `attachments`, when `sealed` is set. */
  @ApiProperty({ type: [CreateMessageSpanDto] })
  @ValidateIf((dto: CreateMessageDto) => dto.sealed == null)
  @IsArray()
  @ArrayMinLength(1, { message: 'At least one span is required' })
  @ArrayMaxSize(MAX_MESSAGE_SPANS)
  @ValidateNested({ each: true })
  @Type(() => CreateMessageSpanDto)
  spans: CreateMessageSpanDto[];

  @ValidateIf((dto: CreateMessageDto) => dto.sealed == null)
  @IsArray()
  attachments: string[];

  /**
   * An encrypted message, base64url. Its id is the message's id and its
   * clientNonce.
   */
  @IsOptional()
  @IsString()
  @MaxLength(MAX_SEALED_MESSAGE_CHARS)
  @ApiPropertyOptional({ type: String })
  sealed?: string;

  @IsOptional()
  @IsInt()
  @Min(0)
  @ApiPropertyOptional({ type: 'integer', nullable: true })
  pendingAttachments: number | null;

  @ApiHideProperty()
  @Exclude()
  searchText: string | null;

  // Pinning fields (excluded - set by moderation actions)
  @ApiHideProperty()
  @Exclude()
  pinned: boolean;

  @ApiHideProperty()
  @Exclude()
  pinnedAt: Date | null;

  @ApiHideProperty()
  @Exclude()
  pinnedBy: string | null;

  // Moderation deletion fields (excluded - set by moderation actions)
  @ApiHideProperty()
  @Exclude()
  deletedBy: string | null;

  @ApiHideProperty()
  @Exclude()
  deletedByReason: string | null;

  // Threading fields (excluded - set by threading system)
  @ApiHideProperty()
  @Exclude()
  parentMessageId: string | null;

  @ApiHideProperty()
  @Exclude()
  replyCount: number;

  @ApiHideProperty()
  @Exclude()
  lastReplyAt: Date | null;

  // Inline reply (quote) reference - client-provided
  @IsOptional()
  @IsString()
  @IsUUID()
  replyToId?: string | null;

  /**
   * The sender's id for this send (a UUID). Retrying with the same one returns
   * the same message instead of creating another.
   */
  @IsOptional()
  @IsUUID()
  @ApiPropertyOptional({ type: String, nullable: true })
  clientNonce?: string | null;
}
