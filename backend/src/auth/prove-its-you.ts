import { BadRequestException, ForbiddenException } from '@nestjs/common';
import type { InstanceService } from '@/instance/instance.service';
import type { OidcApprovalService } from '@/oidc/oidc-approval.service';
import type { OidcProofPurpose } from '@/oidc/oidc-flow.store';
import { passwordSignInOffException } from './account-status.util';
import type { AuthService } from './auth.service';

/**
 * What a signed-in person shows before their session may sign in another
 * device (approving an app, showing a sign-in code). A session alone isn't
 * enough: script running in the page, or a browser left open, has a session
 * and not the password, and can't sign in at the provider.
 *
 * Exactly one of `password` and `oidcFlow`. `purpose` and `nonce` are what the
 * provider sign-in behind `oidcFlow` must have been started for.
 *
 * Refusals are 403, not 401: the session is fine, and clients answer a 401 by
 * refreshing it.
 */
export async function proveItsYou(
  services: {
    authService: AuthService;
    instanceService: InstanceService;
    oidcApprovalService: OidcApprovalService;
  },
  who: { userId: string; sessionId: string },
  proof: {
    password?: string;
    oidcFlow?: string;
    nonce: string;
    purpose: OidcProofPurpose;
  },
): Promise<void> {
  if (proof.oidcFlow) {
    if (proof.password !== undefined) {
      throw new BadRequestException('Send a password or oidcFlow, not both');
    }
    await services.oidcApprovalService.consume(
      proof.oidcFlow,
      who,
      proof.nonce,
      proof.purpose,
    );
    return;
  }
  // A password can't start a session then, on any device
  if (!(await services.instanceService.getSettings()).passwordSignIn) {
    throw passwordSignInOffException();
  }
  if (
    !(await services.authService.checkPassword(who.userId, proof.password!))
  ) {
    throw new ForbiddenException('Wrong password');
  }
}
