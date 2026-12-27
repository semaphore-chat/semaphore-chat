import { Module } from '@nestjs/common';
import { PassportModule } from '@nestjs/passport';
import { ConfigModule, ConfigService } from '@nestjs/config';
import { AuthAttemptLimiterModule } from './auth-attempt-limiter.module';
import { AuthService } from './auth.service';
import { UserModule } from '../user/user.module';
import { LocalStrategy } from './local.strategy';
import { AuthController } from './auth.controller';
import { JwtModule } from '@nestjs/jwt';
import { JwtStrategy } from './jwt.strategy';
import { ACCESS_TOKEN_TTL_SECONDS } from './token-blacklist.service';
import { TokenRevocationModule } from './token-revocation.module';
import { WsAuthService } from './ws-auth.service';
import { PasswordResetService } from './password-reset.service';
import { RefreshTokenGraceService } from './refresh-token-grace.service';
import { DeviceLoginGrantService } from './device-login-grant.service';
import { SignInNoticeService } from './sign-in-notice.service';
import { DeviceLinkController } from './device-link.controller';
import { DeviceLinkService } from './device-link.service';
import { RolesModule } from '@/roles/roles.module';
import { DatabaseModule } from '@/database/database.module';
import { RedisModule } from '@/redis/redis.module';
import { MailerModule } from '@/mailer/mailer.module';
import { InstanceModule } from '@/instance/instance.module';
import { OidcModule } from '@/oidc/oidc.module';
import { RbacGuard } from './rbac.guard';
import { WsJwtAuthGuard } from './ws-jwt-auth.guard';

@Module({
  imports: [
    UserModule,
    RolesModule,
    PassportModule,
    DatabaseModule,
    RedisModule,
    AuthAttemptLimiterModule,
    MailerModule,
    InstanceModule,
    OidcModule,
    TokenRevocationModule,
    JwtModule.registerAsync({
      imports: [ConfigModule],
      inject: [ConfigService],
      useFactory: (configService: ConfigService) => ({
        secret: configService.get<string>('JWT_SECRET'),
        signOptions: { expiresIn: ACCESS_TOKEN_TTL_SECONDS },
      }),
    }),
  ],
  providers: [
    AuthService,
    LocalStrategy,
    JwtStrategy,
    PasswordResetService,
    RefreshTokenGraceService,
    DeviceLoginGrantService,
    SignInNoticeService,
    DeviceLinkService,
    RbacGuard,
    WsAuthService,
    WsJwtAuthGuard,
  ],
  exports: [
    AuthService,
    SignInNoticeService,
    JwtStrategy,
    JwtModule,
    TokenRevocationModule,
    RbacGuard,
    WsAuthService,
    WsJwtAuthGuard,
  ],
  controllers: [AuthController, DeviceLinkController],
})
export class AuthModule {}
