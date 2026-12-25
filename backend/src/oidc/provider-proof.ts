import { createHash } from 'crypto';
import { InstanceRole, type Prisma } from '@prisma/client';

/**
 * The callback on this server's address: part of what a provider is set up
 * with.
 */
export const OIDC_CALLBACK_PATH = '/api/auth/oidc/callback';

/** What a sign-in through the provider depends on. */
export interface ProviderSetup {
  issuerUrl: string;
  issuer: string | null;
  clientId: string;
  /** As stored: sealing a secret again gives another value. */
  clientSecretEnc: string | null;
  scopes: string;
}

/**
 * One value for one provider setup. A link keeps the value of the last
 * sign-in that went through, which tells whether these settings have worked.
 * @param base - This server's public address (publicBaseUrl)
 */
export function providerSetupHash(
  setup: ProviderSetup,
  base: string | null,
): string {
  return createHash('sha256')
    .update(
      JSON.stringify([
        setup.issuerUrl,
        setup.issuer,
        setup.clientId,
        setup.clientSecretEnc,
        setup.scopes,
        base,
      ]),
    )
    .digest('hex');
}

export const PROVE_PROVIDER_FIRST =
  'Sign in once with your provider first, then turn passwords off.';

/** The owners, not banned, with a link to this issuer. */
export const linkedOwnersWhere = (issuer: string): Prisma.UserWhereInput => ({
  role: InstanceRole.OWNER,
  banned: false,
  identities: { some: { issuer } },
});
