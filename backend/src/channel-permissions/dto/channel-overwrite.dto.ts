import { ApiProperty } from '@nestjs/swagger';
import { Type } from 'class-transformer';
import {
  ArrayMaxSize,
  ArrayUnique,
  IsArray,
  IsEnum,
  IsIn,
  IsOptional,
  IsString,
  IsUUID,
  ValidateNested,
} from 'class-validator';
import {
  ChannelPreset,
  ChannelType,
  OverwriteTarget,
  RbacActions,
} from '@prisma/client';
import {
  ChannelPresetValues,
  ChannelTypeValues,
  OverwriteTargetValues,
  RbacActionsValues,
} from '@/common/enums/swagger-enums';

export class ChannelOverwriteDto {
  @ApiProperty({ enum: OverwriteTargetValues, enumName: 'OverwriteTarget' })
  targetType: OverwriteTarget;

  @ApiProperty({ type: String, nullable: true })
  roleId: string | null;

  @ApiProperty({
    enum: RbacActionsValues,
    enumName: 'RbacAction',
    isArray: true,
  })
  allow: RbacActions[];

  @ApiProperty({
    enum: RbacActionsValues,
    enumName: 'RbacAction',
    isArray: true,
  })
  deny: RbacActions[];
}

export class ChannelOverwritesDto {
  channelId: string;

  @ApiProperty({ enum: ChannelPresetValues, enumName: 'ChannelPreset' })
  preset: ChannelPreset;

  @ApiProperty({ type: [ChannelOverwriteDto] })
  overwrites: ChannelOverwriteDto[];

  /** Changes whenever the preset or overwrites do; see `expectedRevision`. */
  revision: string;
}

/** One channel in the management listing (shown even if not viewable). */
export class ManagedChannelDto extends ChannelOverwritesDto {
  name: string;
  @ApiProperty({ enum: ChannelTypeValues, enumName: 'ChannelType' })
  type: ChannelType;
  isPrivate: boolean;
  @ApiProperty({ type: 'integer' })
  position: number;
}

export class ReplaceOverwriteInputDto {
  /** EVERYONE or ROLE. MEMBER overwrites exist in the data model only. */
  @ApiProperty({ enum: OverwriteTargetValues, enumName: 'OverwriteTarget' })
  @IsEnum(OverwriteTarget)
  targetType: OverwriteTarget;

  @ApiProperty({ type: String, required: false, nullable: true })
  @IsOptional()
  @IsUUID()
  roleId?: string | null;

  @ApiProperty({
    enum: RbacActionsValues,
    enumName: 'RbacAction',
    isArray: true,
  })
  @IsArray()
  @ArrayUnique()
  @IsIn(RbacActionsValues, { each: true })
  allow: RbacActions[];

  @ApiProperty({
    enum: RbacActionsValues,
    enumName: 'RbacAction',
    isArray: true,
  })
  @IsArray()
  @ArrayUnique()
  @IsIn(RbacActionsValues, { each: true })
  deny: RbacActions[];
}

export class ReplaceChannelOverwritesDto {
  @ApiProperty({ enum: ChannelPresetValues, enumName: 'ChannelPreset' })
  @IsEnum(ChannelPreset)
  preset: ChannelPreset;

  @ApiProperty({ type: [ReplaceOverwriteInputDto] })
  @IsArray()
  @ArrayMaxSize(250)
  @ValidateNested({ each: true })
  @Type(() => ReplaceOverwriteInputDto)
  overwrites: ReplaceOverwriteInputDto[];

  @ApiProperty({
    required: false,
    description:
      'The `revision` the editor started from. If what is stored has changed since, the save is refused with 409.',
  })
  @IsOptional()
  @IsString()
  expectedRevision?: string;
}
