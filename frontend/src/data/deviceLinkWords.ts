/**
 * What the signed-in device says while it shows a sign-in code (#1170). The same words as core's `wording.rs`,
 * which the desktop app uses: change both together.
 */
export const SHOW_CODE_TITLE = 'Sign in on your phone';
export const SHOW_CODE_ROW_HINT = 'Scan a code instead of typing your password.';
export const SHOW_CODE = 'Show code';
export const SHOW_CODE_PROVE = 'Enter your password to show the code.';
export const SHOW_CODE_PROVE_AT_PROVIDER = 'Sign in with your provider again to show the code.';
export const SHOW_CODE_NO_PROOF_PASSWORDS_OFF =
  "Password sign-in is turned off and this account isn't connected to a sign-in provider. Sign out, then sign in through the provider to connect it.";
export const SHOW_CODE_NO_PROOF =
  "This account has no password and isn't connected to a sign-in provider. Ask an administrator to set a password.";
export const SHOW_CODE_SCAN = 'Scan this with your phone';
export const SHOW_CODE_SCAN_BODY = "On your phone, open Semaphore Chat and tap Scan a code. Don't see it? Update the app.";
export const SHOW_CODE_TYPE_INSTEAD = "Can't scan? Choose Type the code and enter:";
export const SHOW_CODE_LIFE = 'Works for 5 minutes.';
export const COPY_CODE = 'Copy code';
export const SHOW_CODE_REFUSE = "Don't sign in";
export const SHOW_CODE_EXPIRED = 'This code has expired';
export const SHOW_CODE_EXPIRED_BODY = 'Codes only work for a few minutes, and a new code replaces the old one.';
export const SHOW_NEW_CODE = 'Show a new code';
export const SHOW_CODE_UNKNOWN_BODY = 'Check your list of devices.';
export const SEE_DEVICES = 'See your devices';
export const SHOW_CODE_OFFLINE = "Couldn't reach the server. Trying again.";
export const SHOW_CODE_UNREACHABLE = "Couldn't reach the server. Try again.";
export const SHOW_CODE_LOCAL = "Your phone can't reach this address";
export const SHOW_CODE_OFF = "This server doesn't allow signing in with a code.";
export const SHOW_CODE_JUST_OFF = 'Signing in with a code was just turned off on this server.';
export const WRONG_PASSWORD = 'Wrong password';
export const TOO_MANY_TRIES = 'Too many tries. Wait a few minutes, then try again.';

/** What the device waiting to sign in is, for the words about it. */
export type DeviceKind = 'phone' | 'computer' | 'browser' | 'device';

export const approveWords = (kind: DeviceKind) => `Sign in this ${kind}`;
export const confirmTitle = (kind: DeviceKind) => `${approveWords(kind)}?`;
export const sameDigits = (kind: DeviceKind) => `Your ${kind} should show the same number.`;
export const approveWarning = (kind: DeviceKind) =>
  `Only approve ${kind === 'phone' ? "a phone you're holding" : `a ${kind} that's in front of you`}. Nobody from Semaphore Chat will ask you to do this.`;
export const signedInTitle = (kind: DeviceKind) => `Your ${kind} is signed in`;
export const unknownTitle = (kind: DeviceKind) => `We couldn't tell if your ${kind} finished`;
export const wantsIn = (device: string) => `${device} wants to sign in as you.`;
export const nowListed = (device: string) => `${device} is now in your list of devices. You can sign it out there.`;
export const addressIsLocal = (host: string) =>
  `You opened Semaphore Chat at ${host}. Open it at the address your phone uses, then try again.`;
/** The digits for a screen reader, which would otherwise say them as two large numbers. */
export const spokenDigits = (digits: string) => digits.replace(/\s/g, '').split('').join(' ');
export const codeLabel = (letters: string) => `Code for your phone. You can type ${letters} instead.`;
