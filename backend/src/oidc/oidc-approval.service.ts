import {
  BadRequestException,
  ForbiddenException,
  Injectable,
  Logger,
} from '@nestjs/common';
import { ErrorCode } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { OidcFlowStore, OidcProofPurpose } from './oidc-flow.store';
import { OidcSettingsService } from './oidc-settings.service';

/** How long after the provider's answer it works as a proof. */
export const OIDC_APPROVAL_WINDOW_MS = 5 * 60 * 1000;
/** How far the provider's clock may be behind this server's. */
export const AUTH_TIME_LEEWAY_SECONDS = 60;

const expired = () =>
  new BadRequestException('This sign-in has expired. Start again.', {
    description: 'Error',
    errorCode: ErrorCode.OIDC_FLOW_EXPIRED,
  });

/**
 * Lets a sign-in at the provider stand in for the password when an app is
 * approved (POST /auth/desktop/authorize) or a sign-in code is made (POST
 * /auth/device-link).
 */
@Injectable()
export class OidcApprovalService {
  private readonly logger = new Logger(OidcApprovalService.name);

  constructor(
    private readonly flows: OidcFlowStore,
    private readonly settings: OidcSettingsService,
    private readonly db: DatabaseService,
  ) {}

  /**
   * Use up a finished attempt. It works once, soon after, for the account and
   * session it belongs to, and only for the purpose and nonce (an app's
   * challenge) it was started with.
   */
  async consume(
    flowId: string,
    who: { userId: string; sessionId: string },
    codeChallenge: string,
    purpose: OidcProofPurpose,
  ): Promise<void> {
    const flow = await this.flows.read(flowId);
    if (
      flow?.status !== 'done' ||
      flow.proves !== purpose ||
      flow.userId !== who.userId ||
      flow.sessionId !== who.sessionId ||
      flow.codeChallenge !== codeChallenge ||
      !flow.identity ||
      !flow.returnedAt ||
      Date.now() - flow.returnedAt > OIDC_APPROVAL_WINDOW_MS
    ) {
      throw expired();
    }
    const provider = await this.settings.getProvider();
    if (!provider) {
      throw new ForbiddenException('Signing in with a provider is off', {
        description: 'Forbidden',
        errorCode: ErrorCode.OIDC_OFF,
      });
    }
    if (provider.revision !== flow.revision) throw expired();
    // The account may have been unlinked since
    const { issuer, subject, authTime } = flow.identity;
    const link = await this.db.userIdentity.findUnique({
      where: { issuer_subject: { issuer, subject } },
      select: { userId: true },
    });
    if (link?.userId !== who.userId) throw expired();

    if (authTime === undefined) {
      // Refusing would lock app users of such a provider out
      this.logger.warn(
        `App approved by user ${who.userId} without auth_time from the provider`,
      );
    } else if (
      authTime <
      Math.floor(flow.startedAt / 1000) - AUTH_TIME_LEEWAY_SECONDS
    ) {
      this.logger.warn(
        `App approval refused for user ${who.userId}: the provider did not ask for a new sign-in`,
      );
      throw new ForbiddenException(
        'The provider did not ask you to sign in again',
        {
          description: 'Forbidden',
          errorCode: ErrorCode.OIDC_PROVIDER_FAILED,
        },
      );
    }
    if (!(await this.flows.take(flowId))) throw expired();
  }
}
