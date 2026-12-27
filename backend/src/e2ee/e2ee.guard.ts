import { CanActivate, ExecutionContext, Injectable } from '@nestjs/common';
import { AuthenticatedRequest } from '@/types';
import { E2eeService } from './e2ee.service';

/**
 * While the setting is off, refuses every /e2ee route with E2EE_OFF to anyone
 * without a device list.
 */
@Injectable()
export class E2eeOnGuard implements CanActivate {
  constructor(private readonly e2eeService: E2eeService) {}

  async canActivate(context: ExecutionContext): Promise<boolean> {
    const req = context.switchToHttp().getRequest<AuthenticatedRequest>();
    await this.e2eeService.assertAvailable(req.user.id);
    return true;
  }
}
