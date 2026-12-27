import { CanActivate, Injectable } from '@nestjs/common';
import { E2eeService } from './e2ee.service';

/** Refuses every /e2ee route with E2EE_OFF while the setting is off. */
@Injectable()
export class E2eeOnGuard implements CanActivate {
  constructor(private readonly e2eeService: E2eeService) {}

  async canActivate(): Promise<boolean> {
    await this.e2eeService.assertOn();
    return true;
  }
}
