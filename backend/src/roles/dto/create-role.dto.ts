import {
  IsString,
  IsArray,
  ArrayMinSize,
  IsNotEmpty,
  MaxLength,
  IsEnum,
  IsOptional,
  IsInt,
  Min,
  Max,
} from 'class-validator';
import { Transform } from 'class-transformer';
import { RbacActions } from '@prisma/client';
import { ApiProperty, ApiPropertyOptional } from '@nestjs/swagger';
import { RbacActionsValues } from '@/common/enums/swagger-enums';
import { IsRoleColour, IsRoleHoist } from './role-display';

export class CreateRoleDto {
  @ApiProperty({ minLength: 1, maxLength: 50 })
  @Transform(({ value }: { value: unknown }) =>
    typeof value === 'string' ? value.trim() : value,
  )
  @IsString()
  @IsNotEmpty({ message: 'Role name must not be empty' })
  @MaxLength(50, { message: 'Role name must not exceed 50 characters' })
  name: string;

  @ApiProperty({
    enum: RbacActionsValues,
    enumName: 'RbacAction',
    isArray: true,
  })
  @IsArray()
  @IsEnum(RbacActions, { each: true })
  @ArrayMinSize(1, { message: 'Role must have at least one permission' })
  actions: RbacActions[];

  @ApiPropertyOptional({
    description: 'Position for ordering (lower = higher priority)',
    type: 'integer',
  })
  @IsOptional()
  @IsInt()
  @Min(1)
  @Max(100000)
  position?: number;

  @IsRoleColour('Name colour; null or missing for none. Community roles only.')
  colour?: string | null;

  @IsRoleHoist(
    "Show the role's online members as their own group. Community roles only.",
  )
  hoist?: boolean;
}
