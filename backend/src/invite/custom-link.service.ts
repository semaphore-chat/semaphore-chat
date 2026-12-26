import {
  ConflictException,
  ForbiddenException,
  Injectable,
  NotFoundException,
} from '@nestjs/common';
import {
  CommunityCustomLink,
  InstanceRole,
  Prisma,
  RbacActions,
  RegistrationMode,
} from '@prisma/client';
import { customLinkProblem, ErrorCode } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { InstanceService } from '@/instance/instance.service';
import { isPrismaError } from '@/common/utils/prisma.utils';
import { CustomLinkDto } from './dto/custom-link.dto';
import { ChannelAccessService } from '@/roles/channel-access.service';
import {
  lockCommunityShared,
  lockMembershipShared,
} from '@/channels/channel-lock.util';

/** Names that would look like they come from whoever runs the server. */
export const RESERVED_CUSTOM_LINK_NAMES: ReadonlySet<string> = new Set([
  'admin',
  'administrator',
  'announcement',
  'announcements',
  'api',
  'custom',
  'help',
  'invite',
  'join',
  'login',
  'mod',
  'moderator',
  'new',
  'null',
  'official',
  'owner',
  'public',
  'register',
  'security',
  'semaphore',
  'semaphore-chat',
  'server',
  'staff',
  'support',
  'system',
  'undefined',
]);

/** What setting or removing a link takes. */
export const MANAGE_ACTIONS = [
  RbacActions.UPDATE_COMMUNITY,
  RbacActions.CREATE_INVITE,
];

type Actor = { id: string; role: InstanceRole };

const takenException = () =>
  new ConflictException('That name is taken. Try another.', {
    description: 'Conflict',
    errorCode: ErrorCode.CUSTOM_LINK_TAKEN,
  });

const noCommunityException = () => new NotFoundException('Community not found');

/**
 * A community's readable invite link. It is not an InstanceInvite: it can be
 * guessed, so it must never count as one where an invite is what lets a person
 * register.
 */
@Injectable()
export class CustomLinkService {
  constructor(
    private readonly db: DatabaseService,
    private readonly instanceService: InstanceService,
    private readonly channelAccessService: ChannelAccessService,
  ) {}

  async get(communityId: string): Promise<CustomLinkDto> {
    const community = await this.db.community.findUnique({
      where: { id: communityId },
      select: { customLink: { select: { name: true, uses: true } } },
    });
    if (!community) throw noCommunityException();
    return this.toDto(communityId, community.customLink);
  }

  /** `name` is lower case and follows the rules (SetCustomLinkDto). */
  async set(
    actor: Actor,
    communityId: string,
    name: string,
  ): Promise<CustomLinkDto> {
    if (RESERVED_CUSTOM_LINK_NAMES.has(name)) throw takenException();
    // Invite codes are looked up first, so such a name would never open.
    // Without regard to case, as a link is opened. A name holds no wildcards.
    const invite = await this.db.instanceInvite.findFirst({
      where: { code: { equals: name, mode: 'insensitive' } },
      select: { id: true },
    });
    if (invite) throw takenException();

    let link: CommunityCustomLink;
    try {
      link = await this.db.$transaction(async (tx) => {
        await this.assertStillMayManage(tx, actor, communityId);
        // Nothing nested, so that Prisma can make it one ON CONFLICT statement.
        return tx.communityCustomLink.upsert({
          where: { communityId },
          create: { communityId, name },
          update: { name },
        });
      });
    } catch (error) {
      if (isPrismaError(error, 'P2003')) throw noCommunityException();
      if (!isPrismaError(error, 'P2002')) throw error;
      // Two first saves of one name for one community can collide on the name.
      const owner = await this.db.communityCustomLink.findUnique({
        where: { name },
      });
      if (owner?.communityId !== communityId) throw takenException();
      link = owner;
    }
    return this.toDto(communityId, link);
  }

  /** Whether someone without an account may register through a custom link. */
  async allowsSignUp(): Promise<boolean> {
    const { registrationMode } = await this.instanceService.getSettings();
    return registrationMode === RegistrationMode.OPEN;
  }

  async remove(actor: Actor, communityId: string): Promise<void> {
    await this.db.$transaction(async (tx) => {
      await this.assertStillMayManage(tx, actor, communityId);
      await tx.communityCustomLink.deleteMany({ where: { communityId } });
    });
  }

  /**
   * The guard's check again, in the transaction that writes, keeping the
   * actor's membership and roles until commit: a ban or a role removal is
   * either seen here or waits (order in channel-lock.util).
   */
  private async assertStillMayManage(
    tx: Prisma.TransactionClient,
    actor: Actor,
    communityId: string,
  ): Promise<void> {
    if (!(await lockCommunityShared(tx, communityId))) {
      throw noCommunityException();
    }
    if (actor.role === InstanceRole.OWNER) return;
    await lockMembershipShared(tx, actor.id, communityId);
    await this.channelAccessService.lockUserRoles(tx, actor.id, communityId);
    const held = await tx.userRoles.findMany({
      where: { userId: actor.id, communityId, isInstanceRole: false },
      select: { role: { select: { actions: true } } },
    });
    const actions = new Set(held.flatMap((row) => row.role.actions));
    if (!MANAGE_ACTIONS.every((action) => actions.has(action))) {
      throw new ForbiddenException("You can't change this community's link");
    }
  }

  /** The link this text opens, in any case; no query for what can't be one. */
  async findByName(text: string): Promise<CommunityCustomLink | null> {
    const name = text.trim().toLowerCase();
    if (customLinkProblem(name)) return null;
    return this.db.communityCustomLink.findUnique({ where: { name } });
  }

  /**
   * Counts one join. False when the link was renamed or turned off since it
   * was read.
   */
  async countJoin(
    db: Prisma.TransactionClient,
    link: Pick<CommunityCustomLink, 'communityId' | 'name'>,
  ): Promise<boolean> {
    const { count } = await db.communityCustomLink.updateMany({
      where: { communityId: link.communityId, name: link.name },
      data: { uses: { increment: 1 } },
    });
    return count === 1;
  }

  private async toDto(
    communityId: string,
    link: { name: string; uses: number } | null,
  ): Promise<CustomLinkDto> {
    return {
      communityId,
      name: link?.name ?? null,
      uses: link?.uses ?? 0,
      allowsSignUp: await this.allowsSignUp(),
    };
  }
}
