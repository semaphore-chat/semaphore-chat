import {
  BadRequestException,
  ConflictException,
  Injectable,
} from '@nestjs/common';
import { ConfigService } from '@nestjs/config';
import type { OidcSettings } from '@prisma/client';
import { ErrorCode } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { InstanceService } from '@/instance/instance.service';
import {
  CheckOidcProviderDto,
  OidcProviderCheckResponseDto,
  OidcSettingsResponseDto,
  UpdateOidcSettingsDto,
} from './dto/oidc-settings.dto';
import { OidcClient, OidcProvider, OidcProviderError } from './oidc-client';
import {
  OIDC_CALLBACK_PATH,
  PROVE_PROVIDER_FIRST,
  providerSetupHash,
} from './provider-proof';
import {
  isPlainWebAddress,
  publicBaseUrl,
  trimSlashes,
} from './public-url.util';
import { SecretBox } from './secret-box';

const ROW_ID = 1;
export { OIDC_CALLBACK_PATH };

/** A provider people can sign in with right now. */
export interface ActiveOidcProvider extends OidcProvider {
  /** providerSetupHash: kept on a link that signs in with these settings. */
  setupHash: string;
  redirectUri: string;
  /** The web app's sign-in page on the server's own address. */
  startUrl: string;
  buttonText: string;
  autoLaunch: boolean;
  autoRegister: boolean;
}

/** The row as it reads before anyone saved it (the schema's defaults). */
const DEFAULTS: Omit<OidcSettings, 'updatedAt'> = {
  id: ROW_ID,
  enabled: false,
  issuerUrl: '',
  issuer: null,
  clientId: '',
  clientSecretEnc: null,
  scopes: 'openid email profile',
  buttonText: 'Sign in with your provider',
  autoRegister: true,
  autoLaunch: false,
  adminClaim: null,
  publicUrl: null,
  revision: 0,
};

/**
 * The one row of provider settings. The client secret goes in sealed and never
 * comes out: not in an answer, a log or an error.
 */
@Injectable()
export class OidcSettingsService {
  private readonly box: SecretBox;

  constructor(
    private readonly db: DatabaseService,
    private readonly instanceService: InstanceService,
    private readonly client: OidcClient,
    private readonly config: ConfigService,
  ) {
    this.box = new SecretBox(this.config.get<string>('JWT_SECRET') ?? '');
  }

  /**
   * This server's public address (PUBLIC_APP_URL, else the saved setting), or
   * null when it knows none.
   */
  async publicAddress(): Promise<string | null> {
    return this.baseUrl((await this.read()).publicUrl);
  }

  /** The provider, or null while provider sign-in can't be used. */
  async getProvider(): Promise<ActiveOidcProvider | null> {
    const row = await this.read();
    const clientSecret = this.openSecret(row);
    const base = this.baseUrl(row.publicUrl);
    if (!row.enabled || !row.issuer || !row.clientId) return null;
    if (!clientSecret || !base) return null;
    return {
      issuerUrl: row.issuerUrl,
      issuer: row.issuer,
      clientId: row.clientId,
      clientSecret,
      scopes: row.scopes,
      adminClaim: row.adminClaim,
      revision: row.revision,
      setupHash: providerSetupHash(row, base),
      redirectUri: `${base}${OIDC_CALLBACK_PATH}`,
      startUrl: `${base}/#/login`,
      buttonText: row.buttonText,
      autoLaunch: row.autoLaunch,
      autoRegister: row.autoRegister,
    };
  }

  async view(userId: string): Promise<OidcSettingsResponseDto> {
    const row = await this.read();
    const { passwordSignIn } = await this.instanceService.getSettings();
    const secret = this.openSecret(row);
    const base = this.baseUrl(row.publicUrl);
    return {
      enabled: row.enabled,
      issuerUrl: row.issuerUrl,
      issuer: row.issuer,
      clientId: row.clientId,
      scopes: row.scopes,
      buttonText: row.buttonText,
      autoRegister: row.autoRegister,
      autoLaunch: row.autoLaunch,
      adminClaim: row.adminClaim,
      publicUrl: row.publicUrl,
      publicUrlFromEnvironment: Boolean(this.baseUrl(null)),
      redirectUri: base ? `${base}${OIDC_CALLBACK_PATH}` : null,
      hasClientSecret: secret !== null,
      clientSecretUnreadable: row.clientSecretEnc !== null && secret === null,
      passwordSignIn,
      youAreLinked: await this.isLinked(userId, row.issuer),
      youHaveSignedInWithIt: await this.isLinked(
        userId,
        row.issuer,
        this.db,
        providerSetupHash(row, base),
      ),
      insecureHttpAllowed:
        this.config.get<string>('OIDC_ALLOW_INSECURE_HTTP') === 'true',
      accountsWithoutPassword: await this.db.user.count({
        where: { hashedPassword: null },
      }),
    };
  }

  async update(
    userId: string,
    dto: UpdateOidcSettingsDto,
  ): Promise<OidcSettingsResponseDto> {
    const current = await this.db.oidcSettings.upsert({
      where: { id: ROW_ID },
      create: { id: ROW_ID },
      update: {},
    });
    const { passwordSignIn: passwordsNow } =
      await this.instanceService.getSettings();

    const next = {
      enabled: dto.enabled ?? current.enabled,
      issuerUrl: dto.issuerUrl?.trim() ?? current.issuerUrl,
      issuer: current.issuer,
      clientId: dto.clientId?.trim() ?? current.clientId,
      clientSecretEnc: dto.clientSecret
        ? this.box.seal(dto.clientSecret)
        : current.clientSecretEnc,
      scopes: dto.scopes?.trim() ?? current.scopes,
      buttonText: dto.buttonText?.trim() || current.buttonText,
      autoRegister: dto.autoRegister ?? current.autoRegister,
      autoLaunch: dto.autoLaunch ?? current.autoLaunch,
      adminClaim:
        dto.adminClaim === undefined
          ? current.adminClaim
          : dto.adminClaim?.trim() || null,
      publicUrl:
        dto.publicUrl === undefined
          ? current.publicUrl
          : trimSlashes(dto.publicUrl?.trim() ?? '') || null,
    };

    const newIssuerUrl = next.issuerUrl !== current.issuerUrl;
    // Otherwise the stored secret would be sent to whatever the new address is
    if (newIssuerUrl && current.clientSecretEnc && !dto.clientSecret) {
      throw new BadRequestException(
        'Enter the client secret again for a new issuer',
      );
    }
    for (const value of [dto.issuerUrl && next.issuerUrl, next.publicUrl]) {
      if (value && !isPlainWebAddress(value)) {
        throw new BadRequestException(
          'Addresses must be http(s) URLs without a user name, query or #',
        );
      }
    }
    if (newIssuerUrl) next.issuer = null;

    if (next.enabled) {
      if (!this.baseUrl(next.publicUrl)) {
        throw new BadRequestException(
          "Enter this server's public address (or set PUBLIC_APP_URL) first",
        );
      }
      // Turning passwords off leaves only the provider: it has to work
      const touchesProvider =
        (passwordsNow && dto.passwordSignIn === false) ||
        dto.enabled === true ||
        dto.issuerUrl !== undefined ||
        dto.clientId !== undefined ||
        dto.clientSecret !== undefined;
      if (touchesProvider) {
        if (
          !next.issuerUrl ||
          !next.clientId ||
          !next.clientSecretEnc ||
          this.box.open(next.clientSecretEnc) === null
        ) {
          throw new BadRequestException(
            'Enter the issuer, client id and client secret first',
          );
        }
        next.issuer = await this.discoverIssuer(next.issuerUrl);
      }
    }

    const passwordsNext = dto.passwordSignIn ?? passwordsNow;
    // Whatever could leave nobody able to sign in while passwords are off
    const couldLockOut =
      !passwordsNext &&
      (passwordsNow ||
        (current.enabled && !next.enabled) ||
        next.issuer !== current.issuer);
    const turningPasswordsOff = passwordsNow && !passwordsNext;
    const setupNext = providerSetupHash(next, this.baseUrl(next.publicUrl));
    // With passwords off, a mistake in these leaves only the server command
    if (
      !passwordsNow &&
      !passwordsNext &&
      !dto.confirmProviderChange &&
      next.enabled &&
      setupNext !== providerSetupHash(current, this.baseUrl(current.publicUrl))
    ) {
      throw new BadRequestException(
        'Password sign-in is off, so nobody could sign in if these provider settings are wrong. Confirm the change to save it.',
      );
    }
    if (couldLockOut && !next.enabled) {
      throw new BadRequestException(
        passwordsNow
          ? 'Turn the provider on before turning password sign-in off'
          : 'Turn password sign-in back on before turning the provider off',
        { description: 'Bad Request', errorCode: ErrorCode.OIDC_OFF },
      );
    }

    await this.db.$transaction(async (tx) => {
      // Only over the row the checks above read
      const { count } = await tx.oidcSettings.updateMany({
        where: { id: ROW_ID, revision: current.revision },
        data: { ...next, revision: current.revision + 1 },
      });
      if (count === 0) {
        throw new ConflictException(
          'The settings changed while you were saving. Try again.',
        );
      }
      if (couldLockOut && !(await this.isLinked(userId, next.issuer, tx))) {
        throw new BadRequestException(
          'Link your own account to this provider first, or you could be locked out',
        );
      }
      if (
        turningPasswordsOff &&
        !(await this.isLinked(userId, next.issuer, tx, setupNext))
      ) {
        throw new BadRequestException(PROVE_PROVIDER_FIRST);
      }
      if (dto.passwordSignIn !== undefined) {
        await tx.instanceSettings.updateMany({
          data: { passwordSignIn: dto.passwordSignIn },
        });
      }
    });

    return this.view(userId);
  }

  /** Discovery only: no credential is sent, nothing is saved. */
  async check(
    dto: CheckOidcProviderDto,
  ): Promise<OidcProviderCheckResponseDto> {
    const issuerUrl = dto.issuerUrl?.trim() || (await this.read()).issuerUrl;
    if (!isPlainWebAddress(issuerUrl)) {
      throw new BadRequestException('Enter the issuer URL first');
    }
    try {
      return { ok: true, ...(await this.client.inspect(issuerUrl)) };
    } catch (error) {
      if (!(error instanceof OidcProviderError)) throw error;
      return { ok: false, error: error.reason };
    }
  }

  private async discoverIssuer(issuerUrl: string): Promise<string> {
    try {
      return (await this.client.inspect(issuerUrl)).issuer;
    } catch (error) {
      if (!(error instanceof OidcProviderError)) throw error;
      throw new BadRequestException(
        `The provider could not be reached: ${error.reason}`,
        {
          description: 'Bad Request',
          errorCode: ErrorCode.OIDC_PROVIDER_FAILED,
        },
      );
    }
  }

  private async read(): Promise<Omit<OidcSettings, 'updatedAt'>> {
    return (
      (await this.db.oidcSettings.findUnique({ where: { id: ROW_ID } })) ??
      DEFAULTS
    );
  }

  private async isLinked(
    userId: string,
    issuer: string | null,
    db: Pick<DatabaseService, 'userIdentity'> = this.db,
    /** Also asks that the link signed in with this setup. */
    setupHash?: string,
  ): Promise<boolean> {
    if (!issuer) return false;
    const link = await db.userIdentity.findUnique({
      where: { userId_issuer: { userId, issuer } },
      select: { provenWith: true },
    });
    return Boolean(link && (!setupHash || link.provenWith === setupHash));
  }

  private openSecret(row: { clientSecretEnc: string | null }): string | null {
    return row.clientSecretEnc ? this.box.open(row.clientSecretEnc) : null;
  }

  private baseUrl(publicUrl: string | null): string | null {
    return publicBaseUrl(this.config.get<string>('PUBLIC_APP_URL'), publicUrl);
  }
}
