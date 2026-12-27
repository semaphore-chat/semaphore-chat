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
