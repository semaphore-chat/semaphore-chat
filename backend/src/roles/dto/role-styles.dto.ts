import { ApiProperty } from '@nestjs/swagger';

export class RoleStyleDto {
  id: string;
  name: string;

  @ApiProperty({ type: 'integer', description: 'Lower is higher in rank.' })
  position: number;

  @ApiProperty({ type: String, nullable: true })
  colour: string | null;

  hoist: boolean;

  @ApiProperty({
    type: [String],
    description:
      'Who holds the role. Empty when it has neither a colour nor its own group.',
  })
  userIds: string[];
}

export class CommunityRoleStylesDto {
  @ApiProperty({
    type: [RoleStyleDto],
    description:
      'Every role but the default Member one, highest rank first (position, then id).',
  })
  roles: RoleStyleDto[];
}
