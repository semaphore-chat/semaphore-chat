import { BadRequestException } from '@nestjs/common';
import { Role } from '@prisma/client';
import { RoleDto } from './dto/user-roles-response.dto';
import { UpdateRoleDto } from './dto/update-role.dto';

/** The one place a stored role becomes what clients see. */
export function toRoleDto(role: Role): RoleDto {
  return {
    id: role.id,
    name: role.name,
    actions: role.actions,
    createdAt: role.createdAt,
    isDefault: role.isDefault,
    position: role.position,
    colour: role.colour,
    hoist: role.hoist,
  };
}

/**
 * Instance roles and the default Member role have neither a colour nor a group
 * of their own.
 */
export function assertNoDisplayFields(dto: UpdateRoleDto): void {
  const { colour, hoist, baseColour, baseHoist } = dto;
  if ([colour, hoist, baseColour, baseHoist].some((v) => v !== undefined)) {
    throw new BadRequestException(
      'This role cannot have a colour or be shown separately',
    );
  }
}
