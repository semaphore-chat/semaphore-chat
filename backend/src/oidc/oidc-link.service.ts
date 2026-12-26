import {
  ForbiddenException,
  Injectable,
  Logger,
  UnauthorizedException,
} from '@nestjs/common';
import { ErrorCode } from '@semaphore-chat/shared';
import { accountBannedException } from '@/auth/account-status.util';
import { AuthService } from '@/auth/auth.service';
import {
  lockOidcSettings,
  lockSessionToken,
  lockUserForLogin,
} from '@/auth/session-lock.util';
import { DatabaseService } from '@/database/database.service';
import { InstanceService } from '@/instance/instance.service';
import type { Prisma } from '@prisma/client';
import {
  AuthMethodsResponseDto,
  OidcStartLinkedRequestDto,
} from './dto/oidc-link.dto';
import { OidcFlowStore } from './oidc-flow.store';
import { OidcLinkAlertService } from './oidc-link-alert.service';
import { OidcSettingsService } from './oidc-settings.service';
import {
  Attempt,
  Cookies,
  expiredException,
  isUniqueViolation,
  labelOf,
  linkedException,
  notLinkedException,
  offException,
  OidcSignInService,
  short,
} from './oidc-sign-in.service';

/** A signed-in account and the session asking. */
export interface Who {
  userId: string;
  sessionId: string;
}

const passwordSignInOff = () =>
  new ForbiddenException(
    'Password sign-in is off, so the provider can not be unlinked',
    { description: 'Forbidden', errorCode: ErrorCode.PASSWORD_SIGN_IN_OFF },
  );

/**
 * Linking and unlinking from a signed-in account.
 *
 * Lock order, shared with sign-ins, the settings' save, password resets and
 * the admin commands: the OidcSettings row, then the User row, then the
 * session's token, then the link.
 */
@Injectable()
export class OidcLinkService {
  private readonly logger = new Logger(OidcLinkService.name);

  constructor(
    private readonly signIns: OidcSignInService,
    private readonly flows: OidcFlowStore,
    private readonly settings: OidcSettingsService,
    private readonly instanceService: InstanceService,
    private readonly authService: AuthService,
    private readonly db: DatabaseService,
    private readonly alerts: OidcLinkAlertService,
  ) {}

  /** An attempt of this account and session, to link or to prove who they are. */
  async start(who: Who, dto: OidcStartLinkedRequestDto): Promise<Attempt> {
    if (dto.purpose === 'link') {
      await this.requirePassword(who.userId, dto.password!);
      return this.signIns.start({ purpose: 'link', ...who });
    }
    const provider = await this.settings.getProvider();
    if (!provider) throw offException();
    if (!(await this.linkOf(who.userId, provider.issuer))) {
      throw notLinkedException();
    }
    return this.signIns.start({
      purpose: 'confirm',
      codeChallenge: dto.codeChallenge,
      // Apps and pages from before the field only ever approve an app
      proves: dto.confirmFor ?? 'approveApp',
      ...who,
    });
  }

  /**
   * Save the link the person confirmed. It replaces the account's link to this
   * provider: the password was given when the attempt started.
   * @returns The attempt's redirect address, for its cookie
   */
  async confirm(
    flowId: string,
    cookies: Cookies,
    who: Who,
    ipAddress?: string,
  ): Promise<string> {
    const owned = await this.signIns.owned(flowId, cookies);
    if (
      owned?.purpose !== 'link' ||
      owned.userId !== who.userId ||
      owned.sessionId !== who.sessionId
    ) {
      throw expiredException();
    }
    const flow = await this.flows.move(flowId, 'resolved', 'busy');
    if (!flow?.identity) throw expiredException();
    try {
      const { setupHash: provenWith } = await this.signIns.current(flow);
      const { issuer, subject } = flow.identity;
      const label = labelOf(flow.identity);
      const changed = await this.db.$transaction(async (tx) => {
        await this.lockAccount(tx, who);
        const taken = await tx.userIdentity.findUnique({
          where: { issuer_subject: { issuer, subject } },
        });
        if (taken && taken.userId !== who.userId) throw linkedException();
        if (taken) {
          await tx.userIdentity.update({
            where: { id: taken.id },
            data: { label, provenWith },
          });
          return false;
        }
        await tx.userIdentity.deleteMany({
          where: { userId: who.userId, issuer },
        });
        await tx.userIdentity.create({
          data: { userId: who.userId, issuer, subject, label, provenWith },
        });
        return true;
      });
      if (changed) {
        this.alerts.linkChanged(who.userId, ipAddress, who.sessionId);
      }
      this.logger.log(
        `User ${who.userId} linked to the provider (${short(flowId)})`,
      );
    } catch (error) {
      await this.flows.delete(flowId);
      if (isUniqueViolation(error)) throw linkedException();
      throw error;
    }
    await this.flows.delete(flowId);
    return flow.redirectUri;
  }

  /** Remove the account's link. Refused if that could lock the person out. */
  async unlink(who: Who, password: string): Promise<void> {
    await this.requirePassword(who.userId, password);
    // So there is a row to lock
    await this.db.oidcSettings.upsert({
      where: { id: 1 },
      create: { id: 1 },
      update: {},
    });
    const removed = await this.db.$transaction(async (tx) => {
      // Before reading the switch
      await lockOidcSettings(tx);
      const instance = await tx.instanceSettings.findFirst();
      if (instance?.passwordSignIn === false) throw passwordSignInOff();
      await this.lockAccount(tx, who);
      const { count } = await tx.userIdentity.deleteMany({
        where: { userId: who.userId },
      });
      return count;
    });
    if (removed > 0) {
      this.logger.log(`User ${who.userId} unlinked from the provider`);
    }
  }

  async methods(userId: string): Promise<AuthMethodsResponseDto> {
    const user = await this.db.user.findUniqueOrThrow({
      where: { id: userId },
      select: { hashedPassword: true },
    });
    const { passwordSignIn } = await this.instanceService.getSettings();
    const provider = await this.settings.getProvider();
    const link = provider && (await this.linkOf(userId, provider.issuer));
    return {
      hasPassword: user.hashedPassword !== null,
      passwordSignIn,
      provider: provider
        ? {
            buttonText: provider.buttonText,
            linked: Boolean(link),
            label: link?.label ?? null,
          }
        : null,
    };
  }

  private async requirePassword(userId: string, password: string) {
    // Forbidden, not Unauthorized: the session is fine
    if (!(await this.authService.checkPassword(userId, password))) {
      throw new ForbiddenException('Wrong password');
    }
  }

  /**
   * The user, and the session that asked, can't be removed until this commits:
   * a sign-out or revocation that already happened refuses here.
   */
  private async lockAccount(tx: Prisma.TransactionClient, who: Who) {
    const user = await lockUserForLogin(tx, who.userId);
    if (user?.banned) throw accountBannedException();
    if (!user || !(await lockSessionToken(tx, who.userId, who.sessionId))) {
      throw new UnauthorizedException('Sign in again');
    }
  }

  private linkOf(userId: string, issuer: string) {
    return this.db.userIdentity.findUnique({
      where: { userId_issuer: { userId, issuer } },
    });
  }
}
