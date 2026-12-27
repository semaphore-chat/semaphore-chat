import { OmitType, PartialType } from '@nestjs/swagger';
import { CreateMessageDto } from './create-message.dto';

/**
 * On an encrypted edit (`sealed` set), `attachments` left out keeps all the
 * message's files and `[]` removes them all. A list can only name files the
 * message already has.
 */
export class UpdateMessageDto extends PartialType(
  OmitType(CreateMessageDto, ['clientNonce']),
) {}
