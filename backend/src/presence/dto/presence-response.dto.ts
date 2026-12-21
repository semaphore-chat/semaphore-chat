import { ApiProperty } from '@nestjs/swagger';
import {
  PresenceStatusValues,
  type PresenceStatus,
} from '@/common/enums/swagger-enums';

export class UserPresenceResponseDto {
  userId: string;
  isOnline: boolean;

  @ApiProperty({
    enum: PresenceStatusValues,
    enumName: 'PresenceStatus',
    description:
      'online when active, idle when every live connection has been idle past the grace, otherwise offline. isOnline is status !== "offline".',
  })
  status: PresenceStatus;
}

export class BulkPresenceResponseDto {
  @ApiProperty({ type: 'object', additionalProperties: { type: 'boolean' } })
  presence: Record<string, boolean>;

  @ApiProperty({
    type: [String],
    description:
      'The subset of the true presence keys whose user is idle. Idle users remain true in presence.',
  })
  idleUserIds: string[];
}

/** Who of one community is online, for a community-wide "N around" count. */
export class CommunityPresenceResponseDto {
  @ApiProperty({
    type: [String],
    description: 'Ids of the community members who are online now.',
  })
  onlineUserIds: string[];

  @ApiProperty({
    type: [String],
    description:
      'The subset of onlineUserIds whose user is idle. Idle users are still counted as online.',
  })
  idleUserIds: string[];

  @ApiProperty({
    type: 'integer',
    example: 3,
    description: 'onlineUserIds.length',
  })
  onlineCount: number;

  @ApiProperty({
    type: 'integer',
    example: 42,
    description: 'Total members of the community.',
  })
  memberCount: number;
}
