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

// The new device (`data/codeSignIn`). Core's words, with "other device" for "computer".
export const CODE_SWITCH = 'Sign in with a code';
export const USE_A_CODE = 'Use a code';
export const USE_A_PASSWORD = 'Use a password';
export const BACK_TO_SIGN_IN = 'Back to sign in';
export const SCAN_A_CODE = 'Scan a code';
export const TYPE_THE_CODE = 'Type the code';
export const TYPE_PROMPT = 'On your other device, open Settings, then Sessions.';
export const CODE_FIELD = 'Code';
export const CODE_CONTINUE = 'Continue';
export const SCAN_PROMPT = 'Point your camera at the code on your other device.';
export const SCAN_CAMERA = 'Camera';
export const SCAN_CAMERA_STARTING = 'Starting the camera';
export const SCAN_CAMERA_NEEDED = 'Semaphore Chat needs the camera to scan. You can type the code instead.';
export const SCAN_CAMERA_NONE = 'No camera was found. You can type the code instead.';
export const SCAN_CAMERA_IN_USE = 'Something else is using the camera. You can type the code instead.';
export const SCAN_CAMERA_FAILED = "The camera didn't start. You can type the code instead.";
export const NOT_A_SIGN_IN_CODE = "That isn't a Semaphore Chat code.";
export const CODE_PLAIN_HTTP = "This server's address isn't secure.";
export const CODE_OPENED = 'You opened a sign-in code.';
export const CODE_WHOSE_ACCOUNT = 'This signs you in to the account of whoever made the code.';
export const CODE_SIGN_IN_HERE = 'Sign in here';
export const CODE_SIGN_IN_IN_BROWSER = 'Sign in here in the browser';
export const CODE_OPEN_IN_APP = 'Open in the app';
export const CODE_HOME_SCREEN = 'Using the app on your Home Screen? Open it and type the code there.';
export const CODE_APPROVE_TITLE = 'Now approve on your other device';
export const CODE_SAME_DIGITS = 'Your other device should show the same number.';
export const CODE_REFUSED = 'The sign-in was refused on your other device.';
export const CODE_USED = "This code was already used. If that wasn't you, don't approve it on your other device.";
export const CODE_USED_UP = 'This code has expired. Show a new one on your other device.';
export const CODE_NEEDS_NEWER_APP = 'This code needs a newer version of the app.';
export const CODE_SERVER_TOO_OLD = 'This server needs an update before you can sign in with a code.';
export const CODE_DID_NOT_FINISH = "The sign-in didn't finish. Show a new code on your other device.";
export const CODE_SIGNING_IN = 'Signing you in';
export const CODE_TRY_AGAIN = 'Try again';
export const CANCEL = 'Cancel';
export const ALREADY_SIGNED_IN = "You're already signed in";
export const OPEN_SEMAPHORE = 'Open Semaphore Chat';

export const signInTo = (server: string) => `Sign in to ${server}?`;
export const connectingTo = (server: string) => `Connecting to ${server}`;
export const cantReachRetrying = (server: string) => `Can't reach ${server}. Trying again.`;
export const cantReach = (server: string) => `Can't reach ${server}.`;
export const otherServer = (host: string) =>
  `That code is for ${host}. Open that address in your browser to sign in there.`;
export const signedInAs = (name: string) => `Signed in as ${name}`;
/** The account as the notice names it: the username is always in it, the display name alone could be anyone's. */
export const accountName = (username: string, displayName?: string | null) =>
  displayName && displayName !== username ? `${displayName} (@${username})` : username;
export const NOTICE_OK = 'OK';
export const timeLeft = (seconds: number) =>
  `Time left: ${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
