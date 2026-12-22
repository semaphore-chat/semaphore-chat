import { IsBoolean, IsOptional, IsUUID } from 'class-validator';

export class PlaySoundboardSoundDto {
  @IsUUID('all')
  soundId: string;

  /**
   * The sender can publish the sound as a LiveKit track right now, for people
   * on clients that can't play it from the event. Missing means no.
   */
  @IsOptional()
  @IsBoolean()
  canSendTrack?: boolean;
}

export class StopSoundboardSoundDto {
  @IsUUID('all')
  playId: string;
}
