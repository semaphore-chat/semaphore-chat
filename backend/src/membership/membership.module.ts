import { Module } from '@nestjs/common';
import { MembershipService } from './membership.service';
import { MembershipController } from './membership.controller';
import { AcceptInviteController } from './accept-invite.controller';
import { DatabaseModule } from '@/database/database.module';
import { CommunityModule } from '@/community/community.module';
import { RolesModule } from '@/roles/roles.module';
import { WebsocketModule } from '@/websocket/websocket.module';
import { InviteModule } from '@/invite/invite.module';
import { PresenceModule } from '@/presence/presence.module';

@Module({
  imports: [
    DatabaseModule,
    CommunityModule,
    RolesModule,
    WebsocketModule,
    InviteModule,
    PresenceModule,
  ],
  controllers: [MembershipController, AcceptInviteController],
  providers: [MembershipService],
  exports: [MembershipService],
})
export class MembershipModule {}
