import {
  BadGatewayException,
  BadRequestException,
  ConflictException,
  ForbiddenException,
  HttpException,
  Injectable,
  Logger,
  NotFoundException,
  UnauthorizedException,
} from '@nestjs/common';
import { JwtService } from '@nestjs/jwt';
import {
  InstanceInvite,
  Prisma,
  User,
  CommunityCustomLink,
} from '@prisma/client';
import { ErrorCode } from '@semaphore-chat/shared';
import { accountBannedException } from '@/auth/account-status.util';
import { AuthService, DeviceInfo } from '@/auth/auth.service';
import { lockUserForLogin } from '@/auth/session-lock.util';
import { escapeLikePattern } from '@/common/utils/escape-like.util';
import { DatabaseService } from '@/database/database.service';
import { UserEntity } from '@/user/dto/user-response.dto';
import { UserService } from '@/user/user.service';
import {
  AuthorizationRequest,
  OidcClient,
  OidcProviderError,
  ProviderIdentity,
} from './oidc-client';
import {
  flowIdFor,
  newFlowSecret,
  OidcFlow,
  OidcFlowPurpose,
  OidcProofPurpose,
  OidcFlowStore,
  secretMatches,
  flowCookie,
} from './oidc-flow.store';
import {
  ActiveOidcProvider,
  OIDC_CALLBACK_PATH,
  OidcSettingsService,
} from './oidc-settings.service';
import { OidcLinkAlertService } from './oidc-link-alert.service';
import { SignInNoticeService } from '@/auth/sign-in-notice.service';
import { OidcAdminClaimService } from './oidc-admin-claim.service';
import { OidcPictureService } from './oidc-picture.service';
import {
  cleanDisplayName,
  suggestUsername,
  usableEmail,
} from './username-suggestion';

export type Cookies = Record<string, string | undefined>;
export type SessionTokens = { refreshToken: string; accessToken: string };

export type ResolveResult =
  | ({ status: 'signedIn'; redirectUri: string } & SessionTokens)
  | {
      status: 'newAccount';
      canCreate: boolean;
      suggestedUsername: string;
      label?: string;
      emailInUse: boolean;
    }
  /** A link started in settings: `confirm-link` finishes it. */
  | { status: 'confirmLink'; label?: string }
  /** The signed-in person proved themselves at the provider again. */
  | { status: 'confirmed'; redirectUri: string };

export interface Attempt {
  url: string;
  flow: string;
  secret: string;
  redirectUri: string;
}

/** What makes an attempt other than a plain sign-in. */
export interface AttemptFor {
  purpose?: OidcFlowPurpose;
  codeChallenge?: string;
  /** confirm: what it is for. */
  proves?: OidcProofPurpose;
  /** link, confirm: the account and session that asked. */
  userId?: string;
  sessionId?: string;
}

export interface CallbackResult {
  /** Where to send the browser: the web app on the server's own address. */
  location: string;
}

const refusal = (errorCode: ErrorCode) => ({
  description: 'Error',
  errorCode,
});

export const offException = () =>
  new ForbiddenException(
    'Signing in with a provider is off',
    refusal(ErrorCode.OIDC_OFF),
  );
export const expiredException = () =>
  new BadRequestException(
    'This sign-in has expired. Start again.',
    refusal(ErrorCode.OIDC_FLOW_EXPIRED),
  );
const takenException = () =>
  new ConflictException(
    'A user with this username already exists.',
    refusal(ErrorCode.USERNAME_TAKEN),
  );
export const linkedException = () =>
  new ConflictException(
    'This is already linked to an account',
    refusal(ErrorCode.OIDC_ALREADY_LINKED),
  );
export const notLinkedException = () =>
  new ForbiddenException(
    "The person signed in at the provider isn't linked to this account",
    refusal(ErrorCode.OIDC_NOT_LINKED),
  );

export const isUniqueViolation = (error: unknown) =>
  error instanceof Prisma.PrismaClientKnownRequestError &&
  error.code === 'P2002';

/** The first characters of an attempt's id, enough to follow it in logs. */
export const short = (flowId: string) => flowId.slice(0, 8);

export const labelOf = (identity: ProviderIdentity) =>
  cleanDisplayName(identity.email) ??
  cleanDisplayName(identity.name) ??
  cleanDisplayName(identity.preferredUsername);

/**
 * Signing in with the provider. Logs name the attempt, the user and why: never
 * a code, state, token or claim.
 */
@Injectable()
export class OidcSignInService {
  private readonly logger = new Logger(OidcSignInService.name);

  constructor(
    private readonly settings: OidcSettingsService,
    private readonly client: OidcClient,
    private readonly flows: OidcFlowStore,
    private readonly db: DatabaseService,
    private readonly authService: AuthService,
    private readonly userService: UserService,
    private readonly jwtService: JwtService,
    private readonly adminClaims: OidcAdminClaimService,
    private readonly pictures: OidcPictureService,
    private readonly alerts: OidcLinkAlertService,
    private readonly signInNotices: SignInNoticeService,
  ) {}

  async start({
    purpose = 'signIn',
    codeChallenge,
    // A sign-in for a waiting app can go on to approve it
    proves = purpose === 'signIn' && codeChallenge ? 'approveApp' : undefined,
    userId,
    sessionId,
  }: AttemptFor = {}): Promise<Attempt> {
    const provider = await this.settings.getProvider();
    if (!provider) throw offException();

    let request: AuthorizationRequest;
    try {
      request = await this.client.authorizeUrl(provider, {
        redirectUri: provider.redirectUri,
        // An app is approved by signing in again, not by an open session
        ...(codeChallenge && { prompt: 'login' as const }),
      });
    } catch (error) {
      if (!(error instanceof OidcProviderError)) throw error;
      this.logger.warn(`Provider sign-in could not start: ${error.reason}`);
      throw new BadGatewayException(
        'The provider could not be reached',
        refusal(ErrorCode.OIDC_PROVIDER_FAILED),
      );
    }

    const flow = flowIdFor(request.state);
    const { secret, hash } = newFlowSecret();
    await this.flows.create(flow, {
      purpose,
      userId,
      sessionId,
      status: 'started',
      cookieHash: hash,
      nonce: request.nonce,
      codeVerifier: request.codeVerifier,
      revision: provider.revision,
      redirectUri: provider.redirectUri,
      startedAt: Date.now(),
      codeChallenge,
      proves,
    });
    return {
      url: request.url,
      flow,
      secret,
      redirectUri: provider.redirectUri,
    };
  }

  /**
   * The provider's redirect. Never signs anyone in: it checks the answer,
   * stores it and sends the browser to the web app, which asks `resolve`.
   * @param query - The request's query string, without `?`
   */
  async callback(query: string, cookies: Cookies): Promise<CallbackResult> {
    const params = new URLSearchParams(query);
    const state = params.get('state') ?? '';
    const flowId = flowIdFor(state);
    let base: string | undefined;
    let owned = false;

    const answer = (error?: ErrorCode): CallbackResult => {
      const search = new URLSearchParams();
      if (owned) search.set('flow', flowId);
      if (error) search.set('error', error);
      // Without a known server address, a path on this one
      return { location: `${base ?? ''}/#/oidc?${search.toString()}` };
    };

    try {
      const flow = state ? await this.owned(flowId, cookies) : null;
      if (!flow) {
        const provider = await this.settings.getProvider();
        base = provider ? this.baseOf(provider.redirectUri) : undefined;
        this.logger.warn(
          `Provider callback refused: no attempt of this browser (${short(flowId)})`,
        );
        return answer(ErrorCode.OIDC_FLOW_EXPIRED);
      }
      base = this.baseOf(flow.redirectUri);
      owned = true;
      // A second callback changes nothing
      if (!(await this.flows.move(flowId, 'started', 'exchanging'))) {
        return answer(ErrorCode.OIDC_FLOW_EXPIRED);
      }
      try {
        const provider = await this.current(flow);
        if (params.has('error')) {
          throw new OidcProviderError('The provider refused the sign-in');
        }
        const callbackUrl = new URL(flow.redirectUri);
        callbackUrl.search = query;
        const identity = await this.client.exchange(provider, callbackUrl, {
          state,
          nonce: flow.nonce,
          codeVerifier: flow.codeVerifier,
        });
        await this.flows.move(flowId, 'exchanging', 'returned', {
          identity,
          returnedAt: Date.now(),
        });
        return answer();
      } catch (error) {
        await this.flows.delete(flowId);
        throw error;
      }
    } catch (error) {
      if (error instanceof OidcProviderError) {
        this.logger.warn(
          `Provider sign-in failed (${short(flowId)}): ${error.reason}`,
        );
        return answer(ErrorCode.OIDC_PROVIDER_FAILED);
      }
      if (error instanceof HttpException) {
        const body = error.getResponse() as { errorCode?: ErrorCode };
        return answer(body.errorCode ?? ErrorCode.OIDC_FLOW_EXPIRED);
      }
      this.logger.error(
        `Provider callback failed (${short(flowId)}): ${String(error)}`,
      );
      return answer(ErrorCode.OIDC_FLOW_EXPIRED);
    }
  }

  /**
   * What the provider's answer means here: a session for a linked account,
   * otherwise what the person can do. Works once.
   */
  async resolve(
    flowId: string,
    cookies: Cookies,
    device: DeviceInfo,
  ): Promise<ResolveResult> {
    if (!(await this.owned(flowId, cookies))) throw expiredException();
    const flow = await this.flows.move(flowId, 'returned', 'resolved');
    if (!flow?.identity) throw expiredException();
    const provider = await this.current(flow);
    const { identity } = flow;

    const link = await this.db.userIdentity.findUnique({
      where: {
        issuer_subject: {
          issuer: identity.issuer,
          subject: identity.subject,
        },
      },
      include: { user: true },
    });
    if (flow.purpose !== 'signIn') {
      return this.resolveForAccount(
        flowId,
        flow,
        identity,
        link?.user,
        provider,
      );
    }
    if (link) {
      try {
        if (link.user.banned) {
          this.logger.warn(`Login refused: user ${link.userId} is banned`);
          throw accountBannedException();
        }
        const tokens = await this.signIn(
          flowId,
          'resolved',
          link.user,
          device,
          { identityId: link.id, adminClaim: identity.adminClaim },
        );
        // Not `update`: the link may just have been removed
        await this.db.userIdentity.updateMany({
          where: { id: link.id },
          data: {
            lastUsedAt: new Date(),
            label: labelOf(identity),
            provenWith: provider.setupHash,
          },
        });
        return {
          status: 'signedIn',
          redirectUri: flow.redirectUri,
          ...tokens,
        };
      } catch (error) {
        // A refused linked person gets nothing else from this attempt
        await this.flows.delete(flowId);
        throw error;
      }
    }

    const email = usableEmail(identity.email);
    return {
      status: 'newAccount',
      canCreate: provider.autoRegister,
      suggestedUsername: suggestUsername(identity),
      label: labelOf(identity),
      emailInUse: email ? (await this.usersWithEmail(email)).length > 0 : false,
    };
  }

  /**
   * `resolve` for an attempt of a signed-in account. Nothing is changed here:
   * linking and approving an app both need that account's bearer token.
   */
  private async resolveForAccount(
    flowId: string,
    flow: OidcFlow,
    identity: ProviderIdentity,
    linkedTo: User | undefined,
    provider: ActiveOidcProvider,
  ): Promise<ResolveResult> {
    if (flow.purpose === 'link') {
      if (linkedTo && linkedTo.id !== flow.userId) {
        await this.flows.delete(flowId);
        throw linkedException();
      }
      return { status: 'confirmLink', label: labelOf(identity) };
    }
    if (!linkedTo || linkedTo.id !== flow.userId) {
      this.logger.warn(
        `App approval refused: not user ${flow.userId} at the provider (${short(flowId)})`,
      );
      await this.flows.delete(flowId);
      throw notLinkedException();
    }
    await this.db.userIdentity.updateMany({
      where: { userId: linkedTo.id, issuer: identity.issuer },
      data: { provenWith: provider.setupHash },
    });
    // The provider takes the role away here too: a session that only keeps
    // renewing never signs in again
    if (identity.adminClaim === 'user') {
      await this.adminClaims.apply(linkedTo, identity.adminClaim);
    }
    await this.flows.move(flowId, 'resolved', 'done');
    return { status: 'confirmed', redirectUri: flow.redirectUri };
  }

  /**
   * A new account for the person at the provider, in every registration mode.
   * An invite adds its communities.
   */
  async create(
    flowId: string,
    cookies: Cookies,
    device: DeviceInfo,
    username: string,
    inviteCode?: string,
  ): Promise<SessionTokens & { redirectUri: string }> {
    return this.answering(flowId, cookies, async (flow, provider, identity) => {
      if (!provider.autoRegister) {
        throw new ForbiddenException(
          'This server takes no new accounts from the provider',
          refusal(ErrorCode.OIDC_NO_NEW_ACCOUNTS),
        );
      }
      if (await this.linkOf(identity)) throw linkedException();

      let email = usableEmail(identity.email);
      if (email) {
        const holders = await this.usersWithEmail(email);
        if (holders.some((user) => user.banned)) {
          this.logger.warn(
            `New account refused: its email belongs to a banned account (${short(flowId)})`,
          );
          throw accountBannedException();
        }
        if (holders.length > 0) email = undefined;
      }

      // No mode check: the provider decides who gets an account, and the code
      // only says which communities they join
      let invite: InstanceInvite | null = null;
      let customLink: CommunityCustomLink | null = null;
      if (inviteCode) {
        invite = await this.userService.getInvite(inviteCode);
        if (!invite) {
          customLink = await this.userService.getCustomLink(inviteCode);
          if (!customLink) {
            throw new NotFoundException(
              'No invite found for the provided code.',
            );
          }
        }
      }
      await this.requireFreeName(username);

      const user = await this.createAccount(
        {
          username,
          displayName:
            cleanDisplayName(identity.name) ?? username.toLowerCase(),
          email,
          hashedPassword: null,
          invite,
          customLink,
          identity: {
            issuer: identity.issuer,
            subject: identity.subject,
            label: labelOf(identity),
            provenWith: provider.setupHash,
          },
        },
        identity,
      );
      this.logger.log(
        `User ${user.id} created by a provider sign-in (${short(flowId)})`,
      );
      const link = await this.linkOf(identity);
      if (!link) throw new UnauthorizedException();
      const tokens = await this.signIn(flowId, 'busy', user, device, {
        identityId: link.id,
        adminClaim: identity.adminClaim,
      });
      // Not awaited: a picture never holds up or fails a sign-in
      if (identity.picture) {
        void this.pictures.adopt(user, identity.picture, provider.issuer);
      }
      return tokens;
    });
  }

  /**
   * Link the person at the provider to an account that proves itself with its
   * password, counted like a sign-in's.
   */
  async linkExisting(
    flowId: string,
    cookies: Cookies,
    device: DeviceInfo,
    username: string,
    password: string,
  ): Promise<SessionTokens & { redirectUri: string }> {
    return this.answering(
      flowId,
      cookies,
      async (_flow, provider, identity) => {
        const user = await this.authService.validateUser(
          username,
          password,
          device.ipAddress,
        );
        if (!user) throw new UnauthorizedException();
        if (user.banned) throw accountBannedException();

        const identityId = await this.link(user, identity, provider.setupHash);
        this.alerts.linkChanged(user.id, device.ipAddress);
        this.logger.log(
          `User ${user.id} linked to the provider (${short(flowId)})`,
        );
        return this.signIn(flowId, 'busy', user, device, {
          identityId,
          adminClaim: identity.adminClaim,
          // The new link was announced above
          told: true,
        });
      },
    );
  }

  /**
   * Take the attempt for one answer to "create or link". A refusal gives it
   * back, so the person can try another name or password.
   */
  private async answering(
    flowId: string,
    cookies: Cookies,
    work: (
      flow: OidcFlow,
      provider: ActiveOidcProvider,
      identity: ProviderIdentity,
    ) => Promise<SessionTokens>,
  ): Promise<SessionTokens & { redirectUri: string }> {
    await this.ownedSignIn(flowId, cookies);
    const flow = await this.flows.move(flowId, 'resolved', 'busy');
    if (!flow?.identity) throw expiredException();
    try {
      const provider = await this.current(flow);
      const tokens = await work(flow, provider, flow.identity);
      return { ...tokens, redirectUri: flow.redirectUri };
    } catch (error) {
      // Nothing to give back once it is `done`
      await this.flows.move(flowId, 'busy', 'resolved');
      throw error;
    }
  }

  private async signIn(
    flowId: string,
    from: 'resolved' | 'busy',
    user: User | UserEntity,
    device: DeviceInfo,
    {
      identityId,
      adminClaim,
      told = false,
    }: { identityId: string; adminClaim?: string; told?: boolean },
  ): Promise<SessionTokens> {
    // Before the session: a role that could not be taken away fails the sign-in
    if (adminClaim === 'user') {
      await this.adminClaims.apply(user, adminClaim);
    }
    const newDevice =
      !told &&
      (await this.signInNotices.isNewDevice(user.id, device.deviceId));
    const tokens = await this.authService.issueLoginTokens(
      new UserEntity(user),
      device,
      { identityId },
    );
    if (newDevice) {
      this.signInNotices.announce(
        user.id,
        device.ipAddress,
        tokens.accessToken,
      );
    }
    // Only for a sign-in that wasn't refused. The session exists by now, so a
    // role that could not be given waits for the next sign-in.
    if (adminClaim === 'admin') {
      try {
        await this.adminClaims.apply(user, adminClaim);
      } catch (error) {
        this.logger.warn(
          `Could not give user ${user.id} the admin role: ${String(error)}`,
        );
      }
    }
    const claims = this.jwtService.decode<{ sid?: string } | null>(
      tokens.accessToken,
    );
    await this.flows.move(flowId, from, 'done', {
      userId: user.id,
      sessionId: claims?.sid,
    });
    return tokens;
  }

  private async link(
    user: UserEntity,
    identity: ProviderIdentity,
    provenWith: string,
  ): Promise<string> {
    const { issuer, subject } = identity;
    try {
      return await this.db.$transaction(async (tx) => {
        // The password that was checked must still be the account's
        const current = await lockUserForLogin(tx, user.id);
        if (!current || current.hashedPassword !== user.hashedPassword) {
          throw new UnauthorizedException();
        }
        if (current.banned) throw accountBannedException();

        const where = { userId_issuer: { userId: user.id, issuer } };
        if (await tx.userIdentity.findUnique({ where })) {
          // While passwords can't start a session, one mustn't move an
          // account to another person at the provider
          const instance = await tx.instanceSettings.findFirst();
          if (instance?.passwordSignIn === false) throw linkedException();
          await tx.userIdentity.delete({ where });
        }
        const link = await tx.userIdentity.create({
          data: {
            userId: user.id,
            issuer,
            subject,
            label: labelOf(identity),
            provenWith,
          },
        });
        return link.id;
      });
    } catch (error) {
      if (isUniqueViolation(error)) throw linkedException();
      throw error;
    }
  }

  /** `createAccount`, with the answer for two people at once. */
  private async createAccount(
    account: Parameters<UserService['createAccount']>[0],
    identity: ProviderIdentity,
  ): Promise<User> {
    try {
      return await this.userService.createAccount(account);
    } catch (error) {
      if (!isUniqueViolation(error)) throw error;
      // The unique index decided: which one was it?
      if (await this.linkOf(identity)) throw linkedException();
      await this.requireFreeName(account.username);
      if (account.email) {
        return this.createAccount({ ...account, email: undefined }, identity);
      }
      throw error;
    }
  }

  private async requireFreeName(username: string): Promise<void> {
    try {
      await this.userService.checkForFieldConflicts(username);
    } catch (error) {
      if (error instanceof ConflictException) throw takenException();
      throw error;
    }
  }

  private linkOf(identity: ProviderIdentity) {
    return this.db.userIdentity.findUnique({
      where: {
        issuer_subject: {
          issuer: identity.issuer,
          subject: identity.subject,
        },
      },
    });
  }

  /** Compared without case, though the column is case-sensitive. */
  private usersWithEmail(email: string) {
    return this.db.user.findMany({
      where: {
        email: { equals: escapeLikePattern(email), mode: 'insensitive' },
      },
      select: { banned: true },
    });
  }

  /** The attempt, if the cookie says it is this browser's. */
  async owned(flowId: string, cookies: Cookies): Promise<OidcFlow | null> {
    const flow = await this.flows.read(flowId);
    if (!flow) return null;
    const { name } = flowCookie(flowId, flow.redirectUri);
    return secretMatches(cookies[name], flow.cookieHash) ? flow : null;
  }

  private async ownedSignIn(flowId: string, cookies: Cookies): Promise<void> {
    const flow = await this.owned(flowId, cookies);
    if (flow?.purpose !== 'signIn') throw expiredException();
  }

  /** The provider as it is now, if the settings haven't changed since. */
  async current(flow: OidcFlow): Promise<ActiveOidcProvider> {
    const provider = await this.settings.getProvider();
    if (!provider) throw offException();
    if (provider.revision !== flow.revision) throw expiredException();
    return provider;
  }

  private baseOf(redirectUri: string): string {
    return redirectUri.slice(0, -OIDC_CALLBACK_PATH.length);
  }
}
