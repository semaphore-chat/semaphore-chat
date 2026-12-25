import { Module } from '@nestjs/common';
import { AuthModule } from '@/auth/auth.module';
import { DatabaseModule } from '@/database/database.module';
import { FileUploadModule } from '@/file-upload/file-upload.module';
import { InstanceModule } from '@/instance/instance.module';
import { RolesModule } from '@/roles/roles.module';
import { UserModule } from '@/user/user.module';
import { AuthMethodsController } from './auth-methods.controller';
import { OidcAdminClaimService } from './oidc-admin-claim.service';
import { OidcLinkAlertService } from './oidc-link-alert.service';
import { OidcLinkService } from './oidc-link.service';
import { OidcPictureService } from './oidc-picture.service';
import { OidcSignInService } from './oidc-sign-in.service';
import { OidcController } from './oidc.controller';
import { OidcModule } from './oidc.module';

// Apart from OidcModule: InstanceModule imports that one, and AuthModule
// imports InstanceModule
@Module({
  imports: [
    AuthModule,
    DatabaseModule,
    FileUploadModule,
    InstanceModule,
    OidcModule,
    RolesModule,
    UserModule,
  ],
  providers: [
    OidcAdminClaimService,
    OidcLinkAlertService,
    OidcLinkService,
    OidcPictureService,
    OidcSignInService,
  ],
  controllers: [OidcController, AuthMethodsController],
})
export class OidcSignInModule {}
