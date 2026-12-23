import { ApiPropertyOptional, OmitType, PartialType } from '@nestjs/swagger';
import { RbacActions } from '@prisma/client';
import { IsArray, IsEnum, IsOptional } from 'class-validator';
import { RbacActionsValues } from '@/common/enums/swagger-enums';
import { CreateRoleDto } from './create-role.dto';
import { IsRoleColour, IsRoleHoist } from './role-display';

// Declared again: PartialType would let a null hoist through, and on update a
// missing colour does not clear it
export class UpdateRoleDto extends PartialType(
  OmitType(CreateRoleDto, ['colour', 'hoist'] as const),
) {
  @IsRoleColour(
    'Name colour; null clears it, missing leaves it unchanged. Community roles only.',
  )
  colour?: string | null;

  @IsRoleHoist(
    "Show the role's online members as their own group. Community roles only.",
  )
  hoist?: boolean;

  @IsRoleColour(
    'The colour the editor started from. When sent, an unchanged `colour` is not written, and a changed one is refused with 409 if someone else changed it meanwhile.',
  )
  baseColour?: string | null;

  @IsRoleHoist(
    'The value of `hoist` the editor started from. When sent, an unchanged `hoist` is not written.',
  )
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
