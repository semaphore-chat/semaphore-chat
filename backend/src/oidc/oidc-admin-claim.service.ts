import {
  ConflictException,
  Injectable,
  Logger,
  NotFoundException,
} from '@nestjs/common';
import { InstanceRole } from '@prisma/client';
import { isPrismaError } from '@/common/utils/prisma.utils';
import { DatabaseService } from '@/database/database.service';
import { InstanceRolesService } from '@/roles/instance-roles.service';

/**
 * The provider's admin claim: "admin" gives the Instance Admin role, "user"
 * takes it away, anything else (or no claim) changes nothing. Never OWNER, and
 * an owner is left alone. Changes go through InstanceRolesService, so open
 * sessions follow as they do for a change made in the app.
 */
@Injectable()
export class OidcAdminClaimService {
  private readonly logger = new Logger(OidcAdminClaimService.name);

  constructor(
    private readonly roles: InstanceRolesService,
    private readonly db: DatabaseService,
  ) {}

  async apply(
    user: { id: string; role: InstanceRole },
    claim: string | undefined,
  ): Promise<void> {
    if (claim !== 'admin' && claim !== 'user') return;
    if (user.role === InstanceRole.OWNER) return;
    const roleId = await this.roles.createDefaultInstanceRole();
    const held = await this.db.userRoles.count({
      where: { userId: user.id, roleId, isInstanceRole: true },
    });
    if (claim === 'admin') {
      if (held > 0) return;
      try {
        await this.roles.assignUserToInstanceRole(user.id, roleId);
      } catch (error) {
        // Another sign-in gave it at the same moment
        if (!(error instanceof ConflictException)) throw error;
        return;
      }
    } else {
      if (held === 0) return;
      // Nothing keeps the role from being stored twice: remove every one
      for (let left = held; left > 0; left--) {
        try {
          await this.roles.removeUserFromInstanceRole(user.id, roleId);
        } catch (error) {
          if (
            !(error instanceof NotFoundException) &&
            !isPrismaError(error, 'P2025')
          ) {
            throw error;
          }
          break;
        }
      }
    }
    this.logger.log(
      `The provider's claim ${claim === 'admin' ? 'gave' : 'removed'} the admin role of user ${user.id}`,
    );
  }
}
