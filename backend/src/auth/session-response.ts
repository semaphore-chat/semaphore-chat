/**
 * How every way of signing in reads its request and answers with the new
 * session (password, app approval, provider).
 */
import { BadRequestException } from '@nestjs/common';
import type { Request, Response } from 'express';
import type { DeviceInfo } from './auth.service';
import {
  ClientType,
  DEVICE_NAME_HEADER,
  SignInClient,
  hasNativeClientIdentity,
  isNativeClientType,
  parseDeviceName,
  resolveSignInClient,
} from './client-type.util';
import { setAccessTokenCookie, setRefreshTokenCookie } from './cookie-helper';
import { DEVICE_ID_HEADER, parseDeviceId } from './device-id.util';
import type { LoginResponseDto } from './dto/auth-response.dto';

/** Extract device info from request headers. */
export function getDeviceInfo(
  req: Request,
  clientType?: ClientType,
): DeviceInfo {
  const userAgent = req.headers['user-agent'] || '';
  // req.ip respects the TRUST_PROXY setting configured in main.ts
  const ipAddress = req.ip || req.socket?.remoteAddress || '';
  const deviceId = parseDeviceId(req.headers[DEVICE_ID_HEADER]);
  return {
    userAgent,
    ipAddress,
    deviceId,
    clientType,
    // A browser's or the Electron app's name comes from its user agent
    deviceName: isNativeClientType(clientType)
      ? parseDeviceName(req.headers[DEVICE_NAME_HEADER])
      : undefined,
  };
}

/**
 * How to answer a sign-in. Run before anything is spent (a grant's code):
 * a native client that can't identify itself gets to try again.
 */
export function signInClient(req: Request): SignInClient {
  const client = resolveSignInClient(req.headers);
  if (
    isNativeClientType(client.clientType) &&
    !hasNativeClientIdentity(req.headers)
  ) {
    throw new BadRequestException(
      'Native clients must send X-Device-Id and a User-Agent',
    );
  }
  return client;
}

/**
 * Answer a sign-in with its new session's tokens: cookies for web clients
 * (access token for browser media, refresh for sessions), the refresh token
 * in the body for clients that store it themselves. A native client has no
 * use for cookies, and gets none.
 */
export function respondWithNewSession(
  res: Response,
  client: SignInClient,
  tokens: { refreshToken: string; accessToken: string },
): LoginResponseDto {
  if (!isNativeClientType(client.clientType)) {
    setAccessTokenCookie(res, tokens.accessToken);
    setRefreshTokenCookie(res, tokens.refreshToken);
  }

  if (client.tokenDelivery === 'body') {
    return {
      accessToken: tokens.accessToken,
      refreshToken: tokens.refreshToken,
    };
  }
  return { accessToken: tokens.accessToken };
}
