import { createParamDecorator, ExecutionContext } from '@nestjs/common';
import type { Request } from 'express';
import { extractAccessToken } from './access-token-extractor';

/**
 * The session (`sid` claim, the refresh token family) of the request's access
 * token; undefined for a token without one.
 *
 * Only for routes behind JwtAuthGuard: it decodes the token the guard
 * verified (the same extractor), without checking it again.
 */
export const SessionId = createParamDecorator(
  (_data: unknown, context: ExecutionContext): string | undefined => {
    const token = extractAccessToken(
      context.switchToHttp().getRequest<Request>(),
    );
    const payload = token?.split('.')[1];
    if (!payload) return undefined;
    const claims = JSON.parse(
      Buffer.from(payload, 'base64url').toString('utf8'),
    ) as { sid?: unknown };
    return typeof claims.sid === 'string' ? claims.sid : undefined;
  },
);
