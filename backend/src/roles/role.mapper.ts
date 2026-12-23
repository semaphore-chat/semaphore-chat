import { Role } from '@prisma/client';
import { RoleDto } from './dto/user-roles-response.dto';

/** The one place a stored role becomes what clients see. */
export function toRoleDto(role: Role): RoleDto {
  return {
    id: role.id,
    name: role.name,
    actions: role.actions,
    createdAt: role.createdAt,
    isDefault: role.isDefault,
    position: role.position,
  };
}
