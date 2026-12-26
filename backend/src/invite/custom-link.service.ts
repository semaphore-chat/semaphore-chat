import {
  ConflictException,
  Injectable,
  NotFoundException,
} from '@nestjs/common';
import { CommunityCustomLink, Prisma, RegistrationMode } from '@prisma/client';
import { customLinkProblem, ErrorCode } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { InstanceService } from '@/instance/instance.service';
import { isPrismaError } from '@/common/utils/prisma.utils';
import { CustomLinkDto } from './dto/custom-link.dto';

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
  async set(communityId: string, name: string): Promise<CustomLinkDto> {
    if (RESERVED_CUSTOM_LINK_NAMES.has(name)) throw takenException();
    // Invite codes are looked up first, so such a name would never open.
    const invite = await this.db.instanceInvite.findUnique({
      where: { code: name },
      select: { id: true },
    });
    if (invite) throw takenException();

    let link: CommunityCustomLink;
    try {
      // Nothing nested, so that Prisma can make it one ON CONFLICT statement.
      link = await this.db.communityCustomLink.upsert({
        where: { communityId },
        create: { communityId, name },
        update: { name },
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

  async remove(communityId: string): Promise<void> {
    await this.db.communityCustomLink.deleteMany({ where: { communityId } });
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
