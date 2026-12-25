import { Strategy } from 'passport-local';
import { PassportStrategy } from '@nestjs/passport';
import { Injectable, UnauthorizedException } from '@nestjs/common';
import type { Request } from 'express';
import { AuthService } from './auth.service';
import { UserEntity } from '@/user/dto/user-response.dto';
import { InstanceService } from '@/instance/instance.service';
import { passwordSignInOffException } from './account-status.util';

@Injectable()
export class LocalStrategy extends PassportStrategy(Strategy) {
  constructor(
    private authService: AuthService,
    private instanceService: InstanceService,
  ) {
    // The request, for the client address the failed sign-in limit is keyed on
    super({ passReqToCallback: true });
  }

  async validate(
    req: Request,
    username: string,
    password: string,
  ): Promise<UserEntity> {
    // Before the password is looked at: the same answer for every name
    if (!(await this.instanceService.getSettings()).passwordSignIn) {
      throw passwordSignInOffException();
    }
    // req.ip honours TRUST_PROXY (main.ts)
    const user = await this.authService.validateUser(
      username,
      password,
      req.ip,
    );
    if (!user) {
      throw new UnauthorizedException();
    }

    return user;
  }
}
