import { UnauthorizedException } from '@nestjs/common';
import { ErrorCode } from '@semaphore-chat/shared';

/** The 401 for a refused sign-in or refresh of a banned account. */
export function accountBannedException(): UnauthorizedException {
  return new UnauthorizedException('Account has been banned', {
    description: 'Unauthorized',
    errorCode: ErrorCode.ACCOUNT_BANNED,
  });
}

/** The 401 for a refused sign-in or refresh of a deleted account. */
export function accountDeletedException(): UnauthorizedException {
  return new UnauthorizedException('Could not find user', {
    description: 'Unauthorized',
    errorCode: ErrorCode.ACCOUNT_DELETED,
  });
}

/** Whether `error` is the banned-account refusal. */
export function isAccountBannedException(error: unknown): boolean {
  if (!(error instanceof UnauthorizedException)) return false;
  const response = error.getResponse();
  return (
    typeof response === 'object' &&
    response !== null &&
    'errorCode' in response &&
    response.errorCode === ErrorCode.ACCOUNT_BANNED
  );
}
