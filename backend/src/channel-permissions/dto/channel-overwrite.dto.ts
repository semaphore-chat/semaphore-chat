import { ApiProperty } from '@nestjs/swagger';
import { Type } from 'class-transformer';
import {
  ArrayMaxSize,
  ArrayUnique,
  IsArray,
  IsBoolean,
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

  @ApiProperty({
    required: false,
    description:
      'Whether the channel is private, as stored; see `expectedIsPrivate`. Absent from older servers.',
  })
  isPrivate?: boolean;

  @ApiProperty({
    enum: RbacActionsValues,
    enumName: 'RbacAction',
    isArray: true,
    required: false,
    description:
      "The actions this server accepts in an overwrite. Returned for one channel, not by the community listing; absent from older servers. A channel's View (READ_CHANNEL) entries can be edited only when READ_CHANNEL is listed; without it, offer no View controls, whatever `includesView` says.",
  })
  overridableActions?: RbacActions[];

  @ApiProperty({
    type: 'integer',
    required: false,
    description:
      'For a channel that is not private: how many people on its member list see it now, and so stay on the list if it is made private. Returned for one channel, not by the community listing.',
  })
  keptOnListCount?: number;
}

/** One channel in the management listing (shown even if not viewable). */
export class ManagedChannelDto extends ChannelOverwritesDto {
  name: string;
  @ApiProperty({ enum: ChannelTypeValues, enumName: 'ChannelType' })
  type: ChannelType;
  @ApiProperty({ type: Boolean, required: true })
  declare isPrivate: boolean;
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

  @ApiProperty({
    required: false,
    description:
      "The `isPrivate` the editor started from. If the channel's privacy has changed since, the save is refused with 409.",
  })
  @IsOptional()
  @IsBoolean()
  expectedIsPrivate?: boolean;

  @ApiProperty({
    required: false,
    description:
      'Set by editors whose `overwrites` are the whole set including View (READ_CHANNEL) entries. It has no effect unless `overridableActions` lists READ_CHANNEL.',
  })
  @IsOptional()
  @IsBoolean()
  includesView?: boolean;

  @ApiProperty({
    required: false,
    description:
      'Makes the channel private or public in the same transaction as the overwrites. Changing it needs what PATCH /channels/:id needs to change it; if anything is refused, nothing is saved.',
  })
  @IsOptional()
  @IsBoolean()
  isPrivate?: boolean;
}
