import {
  BadRequestException,
  Inject,
  Injectable,
  Logger,
  OnModuleInit,
  UnauthorizedException,
} from '@nestjs/common';
import {
  lockSessionToken,
  lockUserForTokenRotation,
} from '@/auth/session-lock.util';
import { ConfigService } from '@nestjs/config';
import { Cron, CronExpression } from '@nestjs/schedule';
import { createHmac, timingSafeEqual } from 'node:crypto';
import { Agent } from 'node:https';
import { isIP } from 'node:net';
import { parse as legacyUrlParse } from 'node:url';
import * as webpush from 'web-push';
import { DatabaseService } from '@/database/database.service';
import { SubscribePushDto } from './dto/subscribe.dto';
import { PushSubscription } from '@prisma/client';
import {
  classifyAddress,
  guardedLookup,
  isPublicUrl,
  resolvesToPublicOrPrivateNetwork,
} from '@/common/utils/public-address.util';
import {
  PUSH_PRIVATE_HOSTS,
  PushPrivateHosts,
  isPushHostName,
} from './push-private-hosts';
import { isApplePushEndpoint } from './apple-push';
import { DEFAULT_VAPID_SUBJECT, resolveVapidSubject } from './vapid-subject';

/**
 * Domain-separation string used when deriving the push action-token signing
 * key from JWT_SECRET. Never sign action tokens with the raw JWT_SECRET —
 * a token signed with the raw secret could potentially be replayed against
 * the passport JWT strategy.
 */
const ACTION_TOKEN_KEY_INFO = 'semaphore-push-action-v1';

const ACTION_TOKEN_TTL_SECONDS = 7 * 24 * 60 * 60;

/**
 * Domain-separation string for the key that signs DM call decline tokens.
 * A separate key means a mark-read token can never pass as a decline token,
 * or the other way round.
 */
const DM_DECLINE_TOKEN_KEY_INFO = 'semaphore-push-dm-decline-v1';

/** A decline button is only useful while the call rings (30 s). */
export const DM_DECLINE_TOKEN_TTL_SECONDS = 60;

/** What a push lives for at the push service when the caller sets nothing. */
const DEFAULT_PUSH_TTL_SECONDS = 60 * 60 * 24;

/** Browsers' push endpoints are far shorter; the column has no other limit. */
const MAX_ENDPOINT_LENGTH = 2048;

/** A push service that doesn't answer mustn't hold a send open. */
const PUSH_REQUEST_TIMEOUT_MS = 10_000;

/**
 * A user's browsers are a handful. Each subscription costs an outbound HTTPS
 * POST on every send, so the list is capped at registration.
 */
const MAX_SUBSCRIPTIONS_PER_USER = 10;

/** Concurrent sends per user; the rest wait for the next chunk. */
const SEND_CHUNK_SIZE = 5;

/**
 * The raw authority of an absolute URL: everything between `//` and the path,
 * query or fragment. Percent-encoding there is refused because the endpoint
 * is later re-parsed by the sender, and an encoded host can read differently
 * in the two parsers.
 */
function rawAuthority(endpoint: string): string {
  const scheme = /^[a-z][a-z0-9+.-]*:\/\//i.exec(endpoint);
  if (!scheme) return '';
  const rest = endpoint.slice(scheme[0].length);
  const end = rest.search(/[/?#]/);
  return end === -1 ? rest : rest.slice(0, end);
}

/**
 * What a push endpoint must look like (RFC 8030: an HTTPS URL of a push
 * service): https, a host name rather than an IP address, no credentials.
 * Returns the lower-case host name and the port (443 when none is given), or
 * null. Whether that port is allowed, and whether the name is public, are
 * separate checks.
 *
 * The endpoint is read here with WHATWG `URL`, but the sender re-reads the raw
 * string with Node's legacy `url.parse`; both must agree on the authority, so
 * a disagreement is refused rather than sent to another host.
 */
function parsePushEndpoint(
  endpoint: string,
): { host: string; port: number } | null {
  if (endpoint.length > MAX_ENDPOINT_LENGTH) return null;
  let url: URL;
  try {
    url = new URL(endpoint);
  } catch {
    return null;
  }
  if (url.protocol !== 'https:') return null;
  if (url.username || url.password) return null;
  if (/%[0-9a-f]{2}/i.test(rawAuthority(endpoint))) return null;
  const host = url.hostname.toLowerCase();
  // URL keeps the brackets of an IPv6 literal
  if (isIP(host.replace(/^\[|\]$/g, '')) !== 0) return null;
  if (!isPushHostName(host)) return null;
  // URL drops a default port, so '' is 443
  const port = url.port === '' ? 443 : Number(url.port);
  const legacy = legacyUrlParse(endpoint);
  if (
    !legacy.hostname ||
    legacy.hostname.toLowerCase() !== host ||
    (legacy.port === null ? 443 : Number(legacy.port)) !== port
  ) {
    return null;
  }
  return { host, port };
}

/** Push urgency (RFC 8030 section 5.3). */
export type PushUrgency = 'very-low' | 'low' | 'normal' | 'high';

interface ActionTokenPayload {
  u: string;
  n: string;
  exp: number;
}

interface DmDeclineTokenPayload {
  u: string;
  /** The DM group */
  g: string;
  /** The call's id (VoicePresenceService.getDmCallId) */
  c: string;
  exp: number;
}

/** Options for one send. */
export interface PushSendOptions {
  urgency?: PushUrgency;
  /**
   * How long the push service keeps the message for an offline device
   * (RFC 8030 TTL). Defaults to 24 hours.
   */
  ttlSeconds?: number;
  /**
   * Send only to subscriptions whose user agent starts with this prefix.
   * A subscription without a user agent never matches.
   */
  userAgentPrefix?: string;
  /**
   * Do not send to Apple's web push service. Safari/iOS WebKit withdraws
   * the push permission after three pushes that show no notification.
   */
  skipApplePush?: boolean;
}

/** Outcome of one send to all of a user's subscriptions. */
export interface PushSendResult {
  sent: number;
  failed: number;
  /**
   * The HTTP status a push service refused a send with. Expired
   * subscriptions (404/410) are removed instead and leave this unset.
   */
  pushServiceStatusCode?: number;
}

export interface PushNotificationPayload {
  title: string;
  body: string;
  icon?: string;
  badge?: string;
  tag?: string;
  data?: Record<string, unknown>;
}

@Injectable()
export class PushNotificationsService implements OnModuleInit {
  private readonly logger = new Logger(PushNotificationsService.name);
  private isConfigured = false;
  private vapidPublicKey: string | null = null;
  /**
   * Re-checks at connection time what a push endpoint's name resolves to:
   * public addresses only, or also private networks for a host the operator
   * listed in PUSH_PRIVATE_HOSTS. An IP literal is not resolved, so the
   * socket's `createConnection` applies the same rule to it.
   */
  private readonly pushAgent: Agent;

  constructor(
    private readonly configService: ConfigService,
    private readonly databaseService: DatabaseService,
    @Inject(PUSH_PRIVATE_HOSTS)
    private readonly privateHosts: PushPrivateHosts,
  ) {
    this.pushAgent = new Agent({
      lookup: guardedLookup((hostname) =>
        this.privateHosts.allowsHost(hostname),
      ),
    });
    const createConnection = this.pushAgent.createConnection.bind(
      this.pushAgent,
    ) as typeof this.pushAgent.createConnection;
    const guardedCreateConnection: typeof createConnection = (
      options,
      callback,
    ) => {
      const host = options.host;
      if (typeof host === 'string') {
        const literal = host.replace(/^\[|\]$/g, '');
        if (isIP(literal) !== 0 && !this.addressAllowed(literal)) {
          throw new Error(
            `Refusing to connect to a non-public address for ${host}`,
          );
        }
      }
      return createConnection(options, callback);
    };
    this.pushAgent.createConnection = guardedCreateConnection;
  }

  /**
   * Whether a connection may be made to an address: the same rule the
   * connection-time lookup applies. Public addresses are always reachable,
   * private-network ones only for a host the operator listed, and forbidden
   * ones never.
   */
  private addressAllowed(address: string): boolean {
    const kind = classifyAddress(address);
    return (
      kind === 'public' ||
      (kind === 'private-network' && this.privateHosts.allowsHost(address))
    );
  }

  async onModuleInit() {
    const envPublicKey = this.configService.get<string>('VAPID_PUBLIC_KEY');
    const envPrivateKey = this.configService.get<string>('VAPID_PRIVATE_KEY');
    const envSubject = this.configService.get<string>('VAPID_SUBJECT');
    const publicAppUrl = this.configService.get<string>('PUBLIC_APP_URL');

    // Tier 1: Use env vars if both keys are present
    if (envPublicKey && envPrivateKey) {
      const settings = await this.findSettingsForSubject();
      const decision = resolveVapidSubject({
        envSubject,
        storedSubject: settings?.vapidSubject,
        publicAppUrl,
      });
      if (decision.replaceStoredSubject && settings) {
        await this.replaceStoredSubject(settings.id, decision.subject);
      }
      this.applyVapidDetails(
        decision.subject,
        envPublicKey,
        envPrivateKey,
        'env vars',
      );
      return;
    }

    // Tier 2: Check database for stored keys
    try {
      const settings = await this.databaseService.instanceSettings.findFirst();
      if (settings?.vapidPublicKey && settings?.vapidPrivateKey) {
        const decision = resolveVapidSubject({
          envSubject,
          storedSubject: settings.vapidSubject,
          publicAppUrl,
        });
        if (decision.replaceStoredSubject) {
          await this.replaceStoredSubject(settings.id, decision.subject);
        }
        this.applyVapidDetails(
          decision.subject,
          settings.vapidPublicKey,
          settings.vapidPrivateKey,
          'database',
        );
        return;
      }

      // Tier 3: Auto-generate and persist (multi-instance safe)
      const generated = webpush.generateVAPIDKeys();
      const decision = resolveVapidSubject({
        envSubject,
        storedSubject: settings?.vapidSubject,
        publicAppUrl,
      });
      const subject = decision.subject;

      // Persist using conditional write to handle concurrent pod startup.
      // If another instance already wrote keys, updateMany matches 0 rows.
      // Match both null and empty string to handle rows seeded without VAPID data.
      if (settings) {
        const result = await this.databaseService.instanceSettings.updateMany({
          where: {
            id: settings.id,
            OR: [{ vapidPublicKey: null }, { vapidPublicKey: '' }],
          },
          data: {
            vapidPublicKey: generated.publicKey,
            vapidPrivateKey: generated.privateKey,
            vapidSubject: subject,
          },
        });

        if (result.count === 0) {
          // Another instance won the race — reload and use its keys
          const reloaded =
            await this.databaseService.instanceSettings.findFirst();
          if (reloaded?.vapidPublicKey && reloaded?.vapidPrivateKey) {
            const effective = resolveVapidSubject({
              envSubject,
              storedSubject: reloaded.vapidSubject,
              publicAppUrl,
            });
            if (effective.replaceStoredSubject) {
              await this.replaceStoredSubject(reloaded.id, effective.subject);
            }
            this.applyVapidDetails(
              effective.subject,
              reloaded.vapidPublicKey,
              reloaded.vapidPrivateKey,
              'database (concurrent)',
            );
            return;
          }
        }
      } else {
        await this.databaseService.instanceSettings.create({
          data: {
            vapidPublicKey: generated.publicKey,
            vapidPrivateKey: generated.privateKey,
            vapidSubject: subject,
          },
        });
      }

      this.applyVapidDetails(
        subject,
        generated.publicKey,
        generated.privateKey,
        'auto-generated',
      );
    } catch (error) {
      this.logger.error(
        'Failed to initialize VAPID keys from database:',
        error,
      );
    }
  }

  /** The settings row for the stored VAPID subject, if the DB answers. */
  private async findSettingsForSubject() {
    try {
      return await this.databaseService.instanceSettings.findFirst();
    } catch {
      return null;
    }
  }

  /**
   * Save a better subject without touching the keys. Best effort: the
   * subject is also used for this run when the write fails.
   */
  private async replaceStoredSubject(
    settingsId: string,
    subject: string,
  ): Promise<void> {
    try {
      await this.databaseService.instanceSettings.updateMany({
        where: { id: settingsId },
        data: { vapidSubject: subject },
      });
    } catch (error) {
      this.logger.warn(
        'Failed to save the VAPID subject in the database:',
        error,
      );
    }
  }

  private applyVapidDetails(
    subject: string,
    publicKey: string,
    privateKey: string,
    source: string,
  ) {
    try {
      webpush.setVapidDetails(subject, publicKey, privateKey);
      this.vapidPublicKey = publicKey;
      this.isConfigured = true;
      if (subject === DEFAULT_VAPID_SUBJECT) {
        this.logger.warn(
          `Using the default VAPID_SUBJECT ${DEFAULT_VAPID_SUBJECT}, which Apple's push service refuses with 403. Set VAPID_SUBJECT to a real contact (mailto:... or an https address).`,
        );
      }
      this.logger.log(
        `Push notifications configured successfully (source: ${source})`,
      );
    } catch (error) {
      this.logger.error('Failed to configure VAPID details:', error);
    }
  }

  /**
   * Check if push notifications are enabled
   */
  isEnabled(): boolean {
    return this.isConfigured;
  }

  /**
   * Get the VAPID public key for client subscription
   */
  getVapidPublicKey(): string | null {
    return this.vapidPublicKey;
  }

  /**
   * Subscribe a user to push notifications
   * @param sessionId - The caller's session: the subscription ends with it.
   *   Subscribing again moves the subscription to the caller's session.
   */
  async subscribe(
    userId: string,
    dto: SubscribePushDto,
    sessionId?: string,
  ): Promise<PushSubscription> {
    await this.assertValidEndpoint(dto.endpoint);

    // Re-subscribing the same endpoint is always allowed: only the user's
    // other subscriptions count against the cap.
    const others = await this.databaseService.pushSubscription.count({
      where: { userId, NOT: { endpoint: dto.endpoint } },
    });
    if (others >= MAX_SUBSCRIPTIONS_PER_USER) {
      throw new BadRequestException(
        `You already have ${MAX_SUBSCRIPTIONS_PER_USER} push subscriptions`,
      );
    }

    // Cast keys to JSON-compatible format for Prisma
    const keysJson = {
      p256dh: dto.keys.p256dh,
      auth: dto.keys.auth,
    };

    const data = {
      userId,
      keys: keysJson,
      userAgent: dto.userAgent,
      sessionId: sessionId ?? null,
    };

    return this.databaseService.$transaction(async (tx) => {
      // Serialized with the end of the session: either it waits for this
      // transaction and then deletes this row, or it came first and is seen
      // here. The user lock covers bans and the revocations that lock the user
      // exclusively, the token lock every other way a session ends (see
      // session-lock.util). Lock order: User, RefreshToken, PushSubscription.
      const user = await lockUserForTokenRotation(tx, userId);
      const ended =
        !user ||
        user.banned ||
        (sessionId !== undefined &&
          !(await lockSessionToken(tx, userId, sessionId)));
      if (ended) {
        throw new UnauthorizedException('Your session has ended');
      }

      // Upsert - update if endpoint exists, create if not
      return tx.pushSubscription.upsert({
        where: { endpoint: dto.endpoint },
        update: { ...data, updatedAt: new Date() },
        create: { ...data, endpoint: dto.endpoint },
      });
    });
  }

  /**
   * The server POSTs to whatever endpoint is stored here, so an endpoint must
   * be a real push service URL and never an address inside the network.
   */
  private async assertValidEndpoint(endpoint: string): Promise<void> {
    const parsed = this.allowedEndpoint(endpoint);
    const reachable =
      parsed !== null &&
      (this.privateHosts.allowsHost(parsed.host)
        ? await resolvesToPublicOrPrivateNetwork(parsed.host)
        : await isPublicUrl(parsed.host));
    if (!reachable) {
      throw new BadRequestException('That is not a valid push endpoint');
    }
  }

  /**
   * The endpoint's host and port when its shape is allowed: a well-formed
   * push URL (see parsePushEndpoint) on 443, or on a port PUSH_PRIVATE_HOSTS
   * names for that host.
   */
  private allowedEndpoint(
    endpoint: string,
  ): { host: string; port: number } | null {
    const parsed = parsePushEndpoint(endpoint);
    if (!parsed || !this.privateHosts.allowsPort(parsed.host, parsed.port)) {
      return null;
    }
    return parsed;
  }

  /**
   * Unsubscribe a user from push notifications
   */
  async unsubscribe(userId: string, endpoint: string): Promise<void> {
    await this.databaseService.pushSubscription.deleteMany({
      where: { userId, endpoint },
    });
  }

  /**
   * Get all push subscriptions for a user
   */
  async getUserSubscriptions(userId: string): Promise<PushSubscription[]> {
    return this.databaseService.pushSubscription.findMany({
      where: { userId },
    });
  }

  /**
   * Send a push notification to all of a user's subscriptions
   */
  async sendToUser(
    userId: string,
    payload: PushNotificationPayload,
    options: PushSendOptions = {},
  ): Promise<PushSendResult> {
    if (!this.isConfigured) {
      this.logger.debug('Push notifications not configured, skipping');
      return { sent: 0, failed: 0 };
    }

    const allSubscriptions = await this.getUserSubscriptions(userId);
    const prefix = options.userAgentPrefix;
    const matching = prefix
      ? allSubscriptions.filter((subscription) =>
          subscription.userAgent?.startsWith(prefix),
        )
      : allSubscriptions;
    const subscriptions = options.skipApplePush
      ? matching.filter(
          (subscription) => !isApplePushEndpoint(subscription.endpoint),
        )
      : matching;
    if (subscriptions.length === 0) {
      return { sent: 0, failed: 0 };
    }

    let sent = 0;
    let failed = 0;
    let refusalStatus: number | undefined;

    // At most SEND_CHUNK_SIZE outbound POSTs are in flight at a time, so a
    // user's subscription list can't turn one send into an unbounded burst.
    for (
      let start = 0;
      start < subscriptions.length;
      start += SEND_CHUNK_SIZE
    ) {
      const chunk = subscriptions.slice(start, start + SEND_CHUNK_SIZE);
      const results = await Promise.allSettled(
        chunk.map((sub) =>
          this.sendToSubscription(
            sub,
            payload,
            options.urgency ?? 'normal',
            options.ttlSeconds ?? DEFAULT_PUSH_TTL_SECONDS,
          ),
        ),
      );

      for (let i = 0; i < results.length; i++) {
        const result = results[i];
        if (result.status === 'fulfilled') {
          sent++;
        } else {
          failed++;
          // Handle expired/invalid subscriptions
          const reason: unknown = result.reason;
          const statusCode =
            reason && typeof reason === 'object' && 'statusCode' in reason
              ? reason.statusCode
              : undefined;
          if (statusCode === 410 || statusCode === 404) {
            // Subscription expired or not found - remove it
            await this.removeInvalidSubscription(chunk[i].id);
          } else {
            if (typeof statusCode === 'number') {
              refusalStatus = statusCode;
            }
            this.logger.error(
              `Failed to send push to subscription ${chunk[i].id}:`,
              result.reason,
            );
          }
        }
      }
    }

    return refusalStatus === undefined
      ? { sent, failed }
      : { sent, failed, pushServiceStatusCode: refusalStatus };
  }

  /**
   * Send to a specific subscription
   */
  private async sendToSubscription(
    subscription: PushSubscription,
    payload: PushNotificationPayload,
    urgency: PushUrgency,
    ttlSeconds: number,
  ): Promise<void> {
    // Rows from before endpoints were validated, or on a port no longer
    // listed in PUSH_PRIVATE_HOSTS: drop them like a dead subscription
    // (sendToUser removes on 410) instead of connecting. Where the host
    // resolves is checked at connection time by pushAgent's lookup, and a
    // refusal there is a plain failure (DNS can change back).
    if (!this.allowedEndpoint(subscription.endpoint)) {
      throw Object.assign(new Error('Invalid push endpoint'), {
        statusCode: 410,
      });
    }

    const keys = subscription.keys as { p256dh: string; auth: string };

    await webpush.sendNotification(
      {
        endpoint: subscription.endpoint,
        keys: {
          p256dh: keys.p256dh,
          auth: keys.auth,
        },
      },
      JSON.stringify(payload),
      {
        TTL: ttlSeconds,
        urgency,
        // RFC 8291, which every current push service and UnifiedPush's
        // connector decrypt. Explicit rather than the library's default.
        contentEncoding: 'aes128gcm',
        agent: this.pushAgent,
        timeout: PUSH_REQUEST_TIMEOUT_MS,
      },
    );
  }

  /**
   * Remove an invalid/expired subscription
   */
  private async removeInvalidSubscription(
    subscriptionId: string,
  ): Promise<void> {
    try {
      await this.databaseService.pushSubscription.delete({
        where: { id: subscriptionId },
      });
      this.logger.debug(`Removed invalid subscription: ${subscriptionId}`);
    } catch (error) {
      this.logger.error(
        `Failed to remove invalid subscription ${subscriptionId}:`,
        error,
      );
    }
  }

  /**
   * Derive an HMAC signing key from JWT_SECRET for one kind of push token,
   * named by its domain-separation string. Computed lazily (not cached at
   * construction time) so it always reflects the current config, even if
   * JWT_SECRET is loaded after this service is constructed.
   */
  private getTokenKey(keyInfo: string): Buffer | null {
    const jwtSecret = this.configService.get<string>('JWT_SECRET');
    if (!jwtSecret) {
      return null;
    }
    return createHmac('sha256', jwtSecret).update(keyInfo).digest();
  }

  /** `<base64url JSON>.<base64url HMAC>` under the key for `keyInfo`. */
  private signToken(keyInfo: string, payload: object): string | null {
    const key = this.getTokenKey(keyInfo);
    if (!key) {
      return null;
    }
    const payloadB64 = Buffer.from(JSON.stringify(payload)).toString(
      'base64url',
    );
    const signature = createHmac('sha256', key)
      .update(payloadB64)
      .digest('base64url');
    return `${payloadB64}.${signature}`;
  }

  /**
   * The payload of a token signed under `keyInfo` whose `exp` (seconds) is
   * still ahead, or null. Never throws.
   */
  private verifyToken(
    keyInfo: string,
    token: string,
  ): Record<string, unknown> | null {
    const key = this.getTokenKey(keyInfo);
    if (!key) {
      return null;
    }

    const parts = token.split('.');
    if (parts.length !== 2) {
      return null;
    }
    const [payloadB64, signature] = parts;

    const expectedSignature = createHmac('sha256', key)
      .update(payloadB64)
      .digest('base64url');

    const signatureBuf = Buffer.from(signature, 'base64url');
    const expectedBuf = Buffer.from(expectedSignature, 'base64url');
    if (signatureBuf.length !== expectedBuf.length) {
      return null;
    }
    if (!timingSafeEqual(signatureBuf, expectedBuf)) {
      return null;
    }

    let payload: unknown;
    try {
      payload = JSON.parse(
        Buffer.from(payloadB64, 'base64url').toString('utf8'),
      );
    } catch {
      return null;
    }

    if (!payload || typeof payload !== 'object' || Array.isArray(payload)) {
      return null;
    }
    const claims = payload as Record<string, unknown>;
    if (
      typeof claims.exp !== 'number' ||
      claims.exp <= Math.floor(Date.now() / 1000)
    ) {
      return null;
    }
    return claims;
  }

  /**
   * Create a signed, scoped action token that authorizes marking a single
   * notification as read from an unauthenticated push-notification action
   * button. Not single-use — see design doc for rationale.
   */
  createActionToken(userId: string, notificationId: string): string | null {
    const payload: ActionTokenPayload = {
      u: userId,
      n: notificationId,
      exp: Math.floor(Date.now() / 1000) + ACTION_TOKEN_TTL_SECONDS,
    };
    return this.signToken(ACTION_TOKEN_KEY_INFO, payload);
  }

  /**
   * Verify a push action token. Never throws — returns null for any
   * malformed, tampered, or expired token.
   */
  verifyActionToken(
    token: string,
  ): { userId: string; notificationId: string } | null {
    const claims = this.verifyToken(ACTION_TOKEN_KEY_INFO, token);
    if (
      !claims ||
      typeof claims.u !== 'string' ||
      typeof claims.n !== 'string'
    ) {
      return null;
    }
    return { userId: claims.u, notificationId: claims.n };
  }

  /**
   * A token that lets the service worker's Decline button decline one DM
   * call for one user without a session: bound to the call's id, so it
   * cannot decline a later call in the same DM, and short-lived.
   */
  createDmDeclineToken(
    userId: string,
    dmGroupId: string,
    callId: string,
  ): string | null {
    const payload: DmDeclineTokenPayload = {
      u: userId,
      g: dmGroupId,
      c: callId,
      exp: Math.floor(Date.now() / 1000) + DM_DECLINE_TOKEN_TTL_SECONDS,
    };
    return this.signToken(DM_DECLINE_TOKEN_KEY_INFO, payload);
  }

  /** The claims of a valid DM decline token, or null. Never throws. */
  verifyDmDeclineToken(
    token: string,
  ): { userId: string; dmGroupId: string; callId: string } | null {
    const claims = this.verifyToken(DM_DECLINE_TOKEN_KEY_INFO, token);
    if (
      !claims ||
      typeof claims.u !== 'string' ||
      typeof claims.g !== 'string' ||
      typeof claims.c !== 'string'
    ) {
      return null;
    }
    return { userId: claims.u, dmGroupId: claims.g, callId: claims.c };
  }

  /**
   * Clean up expired subscriptions. Runs daily; duplicate runs across
   * replicas are harmless (idempotent deleteMany).
   */
  @Cron(CronExpression.EVERY_DAY_AT_4AM)
  async cleanupExpiredSubscriptions(): Promise<number> {
    // Remove subscriptions older than 30 days that haven't been updated
    const thirtyDaysAgo = new Date();
    thirtyDaysAgo.setDate(thirtyDaysAgo.getDate() - 30);

    const result = await this.databaseService.pushSubscription.deleteMany({
      where: {
        updatedAt: {
          lt: thirtyDaysAgo,
        },
      },
    });

    if (result.count > 0) {
      this.logger.log(`Cleaned up ${result.count} expired push subscriptions`);
    }

    return result.count;
  }
}
