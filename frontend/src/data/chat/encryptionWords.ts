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

// Reactions that did not change
export const CANT_REACT = "Can't change your reactions here yet.";
export const TOO_MANY_REACTIONS = 'You can add up to 20 reactions to a message.';
/** The tab that does the encryption work runs an older version. */
export const RELOAD_FOR_REACTIONS = "Can't change your reactions here. Reload your other tab.";

export const FORKED_HINT = 'This can happen after the server was restored, or if someone has a device you removed.';
export const STARTED_OVER_ELSEWHERE = 'Your encrypted chats were started over on another device.';

// Sending files
export const ENCRYPTING = 'Encrypting…';
export const FILE_CHAT_ENCRYPTED = 'Not sent. This chat is encrypted now.';
/** The tab that does the encryption work runs an older version. */
export const RELOAD_FOR_FILES = 'Not sent. Reload your other tab.';
export const FILE_UNREADABLE = "Couldn't read this file. Remove it and add it again.";
export const WAITING_TO_SEND = 'Waiting to send…';

// Files. `TRY_AGAIN` stands with what failed.
export const TAP_TO_LOAD = 'Tap to load';
export const CLICK_TO_LOAD = 'Click to load';
export const LOADING = 'Loading…';
export const FILE_DAMAGED = "This file is damaged.";
export const FILE_NOT_LOADED = "Couldn't load this file.";
export const FILE_GONE = 'This file is no longer available.';
export const SAVE = 'Save';
export const TAP_SAVE_AGAIN = 'Ready. Tap Save again.';
export const SENT_AN_ATTACHMENT = 'Sent an attachment';
export const ATTACHMENT = 'Attachment';
export const RELOAD_TO_SAVE = "Couldn't save. Reload and try again.";

// Marks on a row
export const NOT_ENCRYPTED = 'Not encrypted';
export const NOT_ENCRYPTED_DETAIL = "Not encrypted · we can't check who wrote this";
export const REMOVED_DEVICE = 'Sent from a removed device';
export const removedDeviceDetail = (name: string | null) =>
  name === null
    ? 'You removed this device from your list. If a message seems odd, check your devices in Settings.'
    : `${name} removed this device from their list. If a message seems odd, ask ${name}.`;
export const NOT_OPEN_YET = 'Not open yet';
export const CANT_OPEN = "Can't open this message on this device";
export const STILL_CANT_OPEN = "Still can't open this message";
export const WHAT_HAPPENED = 'What happened?';
export const WHY_TITLE = "Why it won't open";
export const WHY_BODY =
  "This message is damaged, or this device didn't get what it needs to open it. Your other devices may still show it.";
export const whyAsk = (name: string) => `If not, ask ${name} to send it again.`;
export const UPDATE_TO_READ = 'Update Semaphore Chat to read this';
export const RELOAD = 'Reload';

// An unsent message. `name`: the other person's; null stands for me.
export const SEND = 'Send';
export const WAITING_FOR_ON = 'Waiting until encryption is on.';
export const COULD_NOT_SEND = "Couldn't send.";
export const startedOverUnsent = (name: string | null) =>
  name === null ? 'Not sent. Your encrypted chats were started over.' : `Not sent. ${name} started over on new devices.`;
export const checkingUnsent = (name: string | null) =>
  name === null
    ? "Not sent. Your device list was changed, and the server doesn't show it yet."
    : `Not sent. ${name} changed their devices, and the server doesn't show it yet.`;
export const serverLostUnsent = (name: string | null) =>
  name === null
    ? 'Not sent. The server lost your device list.'
    : `Not sent. The server lost some data. ${name} needs to open Semaphore Chat first.`;
export const removingUnsent = (device: string | null) => `Not sent. ${device ?? 'A device'} is still being removed.`;
export const NO_RECORD_UNSENT = "Not sent. Couldn't check this chat's encryption.";
export const TURN_IT_ON = 'Turn it on';
export const noListUnsent = (name: string | null) =>
  name === null
    ? COULD_NOT_SEND
    : `Not sent. ${name} needs to open an updated Semaphore Chat first.`;
export const WAITING_UNSENT = 'Not sent. Say yes on your other device first.';
export const USE_SERVER_DEVICES = 'Use the devices the server has now';
export const useDevicesWarning = (name: string | null) =>
  name === null
    ? "Someone may be pretending to be you. If you aren't sure, check your other devices first."
    : `Someone may be pretending to be ${name}. If you aren't sure, ask them another way first.`;
export const USE_THEM = 'Use them';

// Writing and editing
export const TOO_LONG = 'This message is too long for an encrypted chat.';
export const EDITED_ELSEWHERE = 'You changed this message on another device';
export const IT_NOW_SAYS = 'It now says:';
export const KEEP_THAT = 'Keep that one';
export const SAVE_MINE = 'Save mine';
export const NEW_TEXT_NOT_OPEN = "Its new text isn't open here yet.";
export const CHANGED_MEANWHILE = 'This changed meanwhile. Look again.';

// "It wasn't me"
export const NOT_ME_TITLE = 'Check your devices';
export const NOT_ME_BODY =
  "Someone may be signed in as you. Look through your devices and sign out any you don't know. Then start over.";
export const SEE_DEVICES = 'See my devices';

/** What the server puts in a notification of an encrypted message (backend/src/messages/sealed.constants.ts). */
export const SEALED_NOTIFICATION_TEXT = 'New encrypted message';
