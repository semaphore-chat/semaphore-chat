import { ApiProperty } from '@nestjs/swagger';
import { UserEntity } from '@/user/dto/user-response.dto';

export class OnlineMemberDto {
  userId: string;
  joinedAt: Date;

  @ApiProperty({ description: 'Online, but away. Still counted as online.' })
  idle: boolean;

  user: UserEntity;
}

export class OnlineMembersDto {
  @ApiProperty({
    type: [OnlineMemberDto],
    description:
      'At most 1000. Holders of a role shown separately come first, by the rank of their highest such role; then by shown name. Roles are not repeated here: see the role styles.',
  })
  members: OnlineMemberDto[];

  @ApiProperty({
    type: 'integer',
    description: 'How many members are online, including any left out.',
  })
  total: number;

  truncated: boolean;
}
