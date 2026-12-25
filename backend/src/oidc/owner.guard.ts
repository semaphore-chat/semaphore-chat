import {
  CanActivate,
  ExecutionContext,
  ForbiddenException,
  Injectable,
} from '@nestjs/common';
import { InstanceRole } from '@prisma/client';

/**
 * Instance owners only, whatever permissions a role grants. For settings that
 * could be used to gain more than the permission to change them.
 */
@Injectable()
export class OwnerGuard implements CanActivate {
  canActivate(context: ExecutionContext): boolean {
    const { user } = context
      .switchToHttp()
      .getRequest<{ user?: { role?: InstanceRole } }>();
    if (user?.role !== InstanceRole.OWNER) {
      throw new ForbiddenException('Only an owner of this server can do this');
    }
    return true;
  }
}
