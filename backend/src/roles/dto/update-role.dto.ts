import { ApiPropertyOptional, PartialType } from '@nestjs/swagger';
import { RbacActions } from '@prisma/client';
import { IsArray, IsEnum, IsOptional } from 'class-validator';
import { RbacActionsValues } from '@/common/enums/swagger-enums';
import { CreateRoleDto } from './create-role.dto';

export class UpdateRoleDto extends PartialType(CreateRoleDto) {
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
