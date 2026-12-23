import { ApiProperty } from '@nestjs/swagger';

export class RoleStyleDto {
  id: string;
  name: string;

  @ApiProperty({ type: 'integer', description: 'Lower is higher in rank.' })
  position: number;

  @ApiProperty({ type: String, nullable: true })
  colour: string | null;

  hoist: boolean;

  @ApiProperty({ type: [String], description: 'Who holds the role.' })
  userIds: string[];
}

export class CommunityRoleStylesDto {
  @ApiProperty({
    type: [RoleStyleDto],
    description:
      'The roles that have a colour or are shown separately, and no others, highest rank first (position, then id). A role that loses both drops off the list.',
  })
  roles: RoleStyleDto[];
}
