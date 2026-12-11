import { IsNotEmpty, IsString } from 'class-validator';

/**
 * Webhook content becomes one PLAINTEXT span, so its length is the shared
 * message limit (MAX_MESSAGE_LENGTH, counted in code points) enforced by
 * MessagesService.create. Counting it here with class-validator's MaxLength
 * would use UTF-16 units and disagree with every other write path.
 */
export class ExecuteWebhookDto {
  @IsString()
  @IsNotEmpty()
  content: string;
}
