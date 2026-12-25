/** What a new account is offered from the provider's claims. */
import { isEmail } from 'class-validator';
import {
  USERNAME_MAX_LENGTH,
  USERNAME_MIN_LENGTH,
} from '@/common/constants/credential-rules.constant';
import { stripBidiControls } from '@/common/utils/bidi.utils';

/** As long as a display name may be (UpdateProfileDto). */
const DISPLAY_NAME_MAX_LENGTH = 32;

interface NameClaims {
  preferredUsername?: string;
  email?: string;
  name?: string;
}

/** The part before `@`: Zitadel sends `name@domain` as the username. */
const localPart = (value: string | undefined) => value?.split('@')[0];

/**
 * `preferred_username`, else the start of the email, else the name, made to
 * fit the username rules. Empty when none of them leaves anything.
 */
export function suggestUsername(claims: NameClaims): string {
  for (const candidate of [
    localPart(claims.preferredUsername),
    localPart(claims.email),
    claims.name,
  ]) {
    const username = (candidate ?? '')
      .trim()
      .toLowerCase()
      .replace(/[^a-z0-9_-]/gu, '-')
      .slice(0, USERNAME_MAX_LENGTH)
      .replace(/^-+|-+$/g, '');
    if (username.length >= USERNAME_MIN_LENGTH) return username;
  }
  return '';
}

/** The provider's name without control and direction characters, or none. */
export function cleanDisplayName(name: string | undefined): string | undefined {
  const cleaned = stripBidiControls(name ?? '')
    .replace(/[\p{Cc}\p{Zl}\p{Zp}]/gu, ' ')
    .replace(/\s+/g, ' ')
    .trim();
  const cut = Array.from(cleaned)
    .slice(0, DISPLAY_NAME_MAX_LENGTH)
    .join('')
    .trim();
  return cut || undefined;
}

/** The provider's email, if it looks like one. */
export function usableEmail(email: string | undefined): string | undefined {
  return email && isEmail(email) ? email : undefined;
}
