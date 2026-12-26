import { IsBoolean } from 'class-validator';

export class UpdateReplayVoicesDto {
  /** The app is keeping other people's voices for a replay. */
  @IsBoolean()
  recording: boolean;
}
