/**
 * What people read about an encrypted chat (#1576), in one place. Names are
 * passed in: the other person's display name.
 */
export const ENCRYPTED = 'Encrypted';
export const encryptedMessageTo = (name: string) => `Encrypted message to ${name}`;
/** A message that isn't open (yet) on this device. */
export const ENCRYPTED_MESSAGE = 'Encrypted message';

export const KEEP_A_COPY =
  'If you lose all your devices and your recovery key, nobody can bring these messages back for you. Keep a copy of anything important somewhere else.';

// Details
export const TURN_ON_ROW = 'Encrypt this chat';
export const TURN_ON_ROW_HINT = "The person running the server can't read it";
export const needsUpdate = (name: string) => `${name} needs to update Semaphore Chat first`;
export const SAY_YES_FIRST = 'Say yes on your other device first';
export const ON_TITLE = 'New messages are encrypted';
export const TURN_OFF = 'Turn off encryption';
export const TURNING_ON = 'Turning on encryption. Not on yet.';
export const TURNING_OFF = 'Turning off encryption. Still on.';
export const COULD_NOT_TURN_ON = "Couldn't turn on encryption.";
export const COULD_NOT_TURN_OFF = "Couldn't turn off encryption. The chat changed meanwhile.";
export const CHANGED_TOO_OFTEN = "This chat's encryption was changed too often. Try again tomorrow.";
export const CANT_CHANGE_ANY_MORE = "This chat can't be changed any more. It stays encrypted.";
export const TRY_AGAIN = 'Try again';
export const CANCEL = 'Cancel';
export const COULD_NOT_DO = "Couldn't do that. Try again.";

// Dialogs
export const ASK_ON_TITLE = 'Encrypt this chat?';
export const askOnBody = (name: string) =>
  `From now on, the person running the server can't read what you and ${name} write here. Older messages stay as they are.`;
export const askOnTold = (name: string) => `${name} is told. Either of you can turn it off again.`;
export const ASK_ON_BUTTON = 'Encrypt chat';
export const ASK_OFF_TITLE = 'Turn off encryption?';
export const ASK_OFF_BODY =
  "New messages here won't be encrypted, and the person running the server could read them. Encrypted messages stay encrypted.";
export const askOffTold = (name: string) => `${name} is told, and chooses before their app sends anything unencrypted.`;
export const callTitle = (name: string) => `Call ${name}?`;
export const CALL_BODY = "Calls aren't encrypted yet. Your messages in this chat are.";
export const START_CALL = 'Start call';

// Lines in the chat
export const ON_LINE = 'Messages from here on are encrypted';
export const onLineBy = (name: string | null) => (name === null ? 'You turned this on.' : `${name} turned this on.`);
export const ON_LINE_SERVER = "The person running the server can't read them.";
export const offLine = (name: string) => `${name} turned encryption off`;
export const OFF_LINE_HINT = "Messages from here on aren't encrypted, unless you turn it back on.";
export const OFF_BY_ME = 'You turned encryption off.';
export const OFF_ELSEWHERE = 'You turned encryption off on another device.';
export const OFF_IGNORED =
  'A device that is no longer in use tried to turn encryption off. This chat stays encrypted.';
export const SETTINGS_CHANGED = "This chat's encryption settings changed after the server was restored.";
export const NOT_ENCRYPTED_DAY = 'not encrypted';
export const startedOverLine = (name: string) => `${name} started over on new devices.`;
export const startedOverTitle = (name: string) => `${name} started over`;
export const startedOverBody = (name: string) =>
  `${name} set up Semaphore Chat again without their earlier devices. They can't read your older encrypted messages. New ones reach them as usual.`;
export const STARTED_OVER_ASK = 'If that seems odd, ask them in person or on a call before you write anything private.';
export const GOT_IT = 'Got it';
export const nobodyCanRead = (name: string) =>
  `${name} has no device that can read this right now. They may never be able to read what you write.`;

// Above or instead of the box
export const STOPPED_SENDING = 'Your app has stopped sending until you choose.';
export const WRITE_WITHOUT = 'Write without encryption';
export const TURN_BACK_ON = 'Turn it back on';
export const FINISHING =
  "This device doesn't know yet whether this chat is encrypted. Finishing setup.";
export const WAITING_TITLE = 'Encrypted messages are waiting';
export const WAITING_BODY =
  'To read them here, open Semaphore Chat on a device you already use and say that this is you.';
export const WAITING_BOX = 'Say yes on your other device to write here';
export const THAT_WAS_ME = 'That was me';
export const NOT_ME = "It wasn't me";
export const NO_KEYS = "Can't read this browser's keys. Try again.";
export const UPDATE_TO_WRITE = 'Update Semaphore Chat to write here.';

// What is not possible yet
export const NO_FILES = "Photos and files can't be sent in encrypted chats yet.";
export const NO_NEW_REACTIONS = "Reactions can't be added in encrypted chats yet.";
export const FORKED_HINT = 'This can happen after the server was restored, or if someone has a device you removed.';
export const STARTED_OVER_ELSEWHERE = 'Your encrypted chats were started over on another device.';
