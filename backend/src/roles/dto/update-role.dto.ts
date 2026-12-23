import { ApiPropertyOptional, OmitType, PartialType } from '@nestjs/swagger';
import { RbacActions } from '@prisma/client';
import { IsArray, IsEnum, IsOptional } from 'class-validator';
import { RbacActionsValues } from '@/common/enums/swagger-enums';
import { CreateRoleDto } from './create-role.dto';
import { IsRoleColour, IsRoleHoist } from './role-display';

// hoist is declared again: PartialType would let null through
export class UpdateRoleDto extends PartialType(
  OmitType(CreateRoleDto, ['hoist'] as const),
) {
  @IsRoleHoist(
    "Show the role's online members as their own group. Community roles only.",
  )
  hoist?: boolean;

  @IsRoleColour(
    'The colour the editor started from. When sent, an unchanged `colour` is not written, and a changed one is refused with 409 if someone else changed it meanwhile.',
  )
  baseColour?: string | null;

  @IsRoleHoist('As `baseColour`, for `hoist`.')
  baseHoist?: boolean;

  @ApiPropertyOptional({
    description:
      'The actions the editor started from. When sent, only the difference between it and `actions` is applied to what is stored, so changes made meanwhile are kept.',
    enum: RbacActionsValues,
    enumName: 'RbacAction',
    isArray: true,
  })
  @IsOptional()
  @IsArray()
  @IsEnum(RbacActions, { each: true })
  baseActions?: RbacActions[];
}
