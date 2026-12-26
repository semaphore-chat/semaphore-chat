import { Module } from '@nestjs/common';
import { InviteService } from './invite.service';
import { InviteController } from './invite.controller';
import { DatabaseModule } from '../database/database.module';
import { RolesModule } from '@/roles/roles.module';
import { InstanceModule } from '@/instance/instance.module';
import { CustomLinkService } from './custom-link.service';

@Module({
  imports: [DatabaseModule, RolesModule, InstanceModule],
  providers: [InviteService, CustomLinkService],
  controllers: [InviteController],
  exports: [InviteService, CustomLinkService],
})
export class InviteModule {}
