/** What people read about which of their devices can read their encrypted chats (#1576). */
export const QUESTION_TITLE = 'New sign-in. Is this you?';
export const NEW_DEVICE = 'A new device';
export const SIGNED_IN_NOW = 'Signed in just now';
export const signedInAgo = (ago: string) => `Signed in ${ago}`;
export const OLDER_LABEL = 'Show older messages too';
export const OLDER_HINT = 'Your encrypted messages from before today';
export const YES_WARNING =
  "Say yes only if you're signing in right now. It will be able to read your encrypted messages.";
export const NO_BUTTON = 'No, sign it out';
export const YES_BUTTON = "Yes, that's me";
export const DOUBT = "Your devices don't agree. Check your devices in Settings, Sessions.";
export const FULL = 'You already have 10 devices. Sign one out first, in Settings, Sessions.';
export const FAILED = "Couldn't do that. Try again.";
export const SIGNED_OUT_LATER = "That device will be signed out as soon as you're online again.";
export const DENIED_TITLE = 'Signed out';
export const DENIED_BODY = "That device is signed out and got nothing. If it wasn't you, change your password.";
export const DENIED_PLAIN = "That device is signed out. If it wasn't you, change your password.";
export const DENIED_LISTED =
  "That device is signed out. It's still on your device list and will be removed as soon as this browser can. If it wasn't you, change your password.";
export const DONE = 'Done';
export const isReady = (device: string) => `${device} is ready`;
export const canReadNow = (device: string) => `${device} can read your encrypted chats now`;

// Settings > Sessions
export const ROW_ASK = 'Is this you?';
export const ANSWER = 'Answer';
export const answerFor = (device: string) => `Answer for ${device}`;
export const CAN_READ = 'Can read your encrypted chats';
export const THIS_WAITS = 'Waiting for your yes on another device';
export const STARTED_OVER =
  'Your encrypted chats were started over on another device. Not you? Change your password.';
export const REMOVED = 'This device was removed from your encrypted chats.';
export const TOO_OLD_BROWSER = 'This browser is too old for encrypted chats.';
export const UPDATE_APP = 'Update Semaphore Chat to use encrypted chats here.';
export const RELOAD = 'Reload';
export const CANT_OPEN = "This browser can't open its encryption keys.";
export const DISAGREE = "Your devices don't agree.";
export const NO_DEVICES = "I don't have my other devices";
export const START_OVER_TITLE = 'Start over?';
export const CANT_BE_BROUGHT_BACK = "Your encrypted messages can't be brought back.";
/** The same, for someone whose recovery key would still bring them back. */
export const RECOVERY_LOST_TOO =
  "If you start over, your recovery key stops working and your encrypted messages can't be brought back.";
export const START_OVER = 'Start over';
export const CLOCK_WRONG = "This device's clock is wrong.";
export const RECOVERY_IN_APPS = 'Make a recovery key in the desktop or Android app.';
export const RECOVERY_KEY = 'Recovery key';
export const HAVE_RECOVERY_KEY = 'You have a recovery key.';
export const REMOVE_RECOVERY_KEY = 'Remove recovery key';
export const RECOVERY_REMOVE_ASK =
  "Remove your recovery key? If you lose all your devices, your encrypted messages can't be brought back.";
export const RECOVERY_ADDED = 'Recovery key added. Not you? Remove it and change your password.';
export const USE_RECOVERY_KEY_IN_APPS = 'Have a recovery key? Use it in the desktop or Android app.';
export const SEND_OLDER = 'Send older messages to this device';
export const SENDING_OLDER = 'Sending older messages';
export const sendOlderTo = (device: string) => `${SEND_OLDER}: ${device}`;
export const sendingOlderTo = (device: string) => `${SENDING_OLDER}: ${device}`;
export const signedOutStillListed = (device: string) =>
  `Signed out of ${device}. It's still on your device list.`;
export const SIGNED_OUT_SOME_LISTED = 'Signed out the other devices. They are still on your device list.';
export const SIGNED_OUT_DEVICE = 'Signed-out device';
export const REMOVE = 'Remove';
export const removedDevice = 'Removed that device';

// Sign out: what is asked about first
// On a browser stopped by a start over on another device, or by lists that disagree
export const MAY_HOLD_ONLY_KEYS =
  "This device may have the only keys to your older encrypted messages.";
export const OLDER_STILL_SENDING = 'Older messages are still being sent to your other device.';
export const KEYS_NOT_DELETED = "Couldn't delete this device's keys.";
export const LAST_DEVICE_WARNING =
  "This is your last device. If you sign out, your encrypted messages can't be opened again without your recovery key.";
export const SIGN_OUT_KEEP = "Sign out and keep this device's keys";
export const SIGN_OUT_DELETE = 'Sign out and delete them';
