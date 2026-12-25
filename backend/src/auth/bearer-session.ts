import { UnauthorizedException } from '@nestjs/common';
import type { JwtService } from '@nestjs/jwt';
import type { AuthenticatedRequest } from '@/types';
import type { AccessTokenClaims } from './token-blacklist.service';

/**
 * The claims of the access token in the Authorization header, for what a page
 * must prove with a token it holds in memory: never the cookie alone, so
 * another site can't do it through a cross-site request.
 *
 * Only behind JwtAuthGuard, which verified the same token (the header comes
 * first in extractAccessToken), so decoding is enough.
 */
export function bearerSession(
  req: AuthenticatedRequest,
  jwtService: JwtService,
  missingHeader: string,
): AccessTokenClaims & { sid: string } {
  const header = req.headers.authorization;
  const bearer = header?.startsWith('Bearer ')
    ? header.slice('Bearer '.length)
    : undefined;
  if (!bearer) throw new UnauthorizedException(missingHeader);
  const claims = jwtService.decode<AccessTokenClaims | null>(bearer);
  if (!claims || claims.sub !== req.user.id || typeof claims.sid !== 'string') {
    // Tokens from before sessions were tracked can't vouch for a session
    throw new UnauthorizedException('Sign in again to approve this');
  }
  return { ...claims, sid: claims.sid };
}
