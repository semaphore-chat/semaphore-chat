/**
 * Stable codes for errors, on REST responses and socket `exception` events.
 *
 * This list is append-only: a released code is never renamed, reused or given
 * a new meaning, because clients on old versions keep reading it. A client must
 * also expect codes it doesn't know. It handles those by `retryable` and the
 * HTTP status, and shows `message`.
 */
export enum ErrorCode {
  // One for each HTTP status we answer with, from the status alone. Most errors
  // have only these until their site needs a more specific code below.
  BAD_REQUEST = 'BAD_REQUEST',
  VALIDATION_FAILED = 'VALIDATION_FAILED',
  UNAUTHENTICATED = 'UNAUTHENTICATED',
  FORBIDDEN = 'FORBIDDEN',
  NOT_FOUND = 'NOT_FOUND',
  CONFLICT = 'CONFLICT',
  PAYLOAD_TOO_LARGE = 'PAYLOAD_TOO_LARGE',
  UNPROCESSABLE = 'UNPROCESSABLE',
  RATE_LIMITED = 'RATE_LIMITED',
  INTERNAL = 'INTERNAL',
  UNAVAILABLE = 'UNAVAILABLE',
  /** A status with no code of its own. */
  UNKNOWN = 'UNKNOWN',

  // Sending a message
  MESSAGE_TARGET_INVALID = 'MESSAGE_TARGET_INVALID',
  QUOTE_NOT_FOUND = 'QUOTE_NOT_FOUND',
  QUOTE_OTHER_CONTEXT = 'QUOTE_OTHER_CONTEXT',
  SLOWMODE = 'SLOWMODE',
  TIMED_OUT = 'TIMED_OUT',
  /** This clientNonce was already used, for a message somewhere else. */
  NONCE_CONFLICT = 'NONCE_CONFLICT',
  /** A retry of a send whose message has since been deleted. */
  MESSAGE_DELETED = 'MESSAGE_DELETED',
  /** The 1:1 DM's other member blocked this user, or was blocked by them. */
  DM_BLOCKED = 'DM_BLOCKED',
  /** The message text is longer than MAX_MESSAGE_LENGTH code points. */
  MESSAGE_TOO_LONG = 'MESSAGE_TOO_LONG',

  // Sessions
  /**
   * The request didn't say which of the caller's sessions is current (no
   * refresh cookie, and an access token without a live session). The caller
   * is signed in, so this is a 400, not a 401.
   */
  CURRENT_SESSION_UNKNOWN = 'CURRENT_SESSION_UNKNOWN',

  // Files
  ATTACH_NOT_ALLOWED = 'ATTACH_NOT_ALLOWED',
  FILE_NOT_OWNED = 'FILE_NOT_OWNED',
  UPLOAD_TARGET_NOT_ALLOWED = 'UPLOAD_TARGET_NOT_ALLOWED',
  STORAGE_QUOTA_EXCEEDED = 'STORAGE_QUOTA_EXCEEDED',

  // Replays
  /** The share isn't H.264, so the replay buffer can't record it. */
  REPLAY_UNSUPPORTED_CODEC = 'REPLAY_UNSUPPORTED_CODEC',
  /** The upload a clip was to be made of is gone: it may be sent again. */
  CLIP_UPLOAD_NOT_FOUND = 'CLIP_UPLOAD_NOT_FOUND',
  /** A new clip can't be posted where asked. It can still go to the library. */
  CLIP_DESTINATION_REFUSED = 'CLIP_DESTINATION_REFUSED',

  // Instance invites
  /** No invite exists for the code. */
  INVITE_NOT_FOUND = 'INVITE_NOT_FOUND',
  INVITE_EXPIRED = 'INVITE_EXPIRED',
  /** The invite reached its maximum number of uses. */
  INVITE_EXHAUSTED = 'INVITE_EXHAUSTED',
  INVITE_DISABLED = 'INVITE_DISABLED',

  // Accounts
  /** The account is banned. Sent only by sign-in and refresh. */
  ACCOUNT_BANNED = 'ACCOUNT_BANNED',
  /** The account was deleted. Sent only by refresh. */
  ACCOUNT_DELETED = 'ACCOUNT_DELETED',

  // Soundboard
  /** Playing a sound needs you to be in that channel's call. */
  SOUNDBOARD_NOT_IN_CALL = 'SOUNDBOARD_NOT_IN_CALL',
  /** A moderator server-muted you in this channel. */
  SOUNDBOARD_SERVER_MUTED = 'SOUNDBOARD_SERVER_MUTED',
  /** You are deafened. */
  SOUNDBOARD_DEAFENED = 'SOUNDBOARD_DEAFENED',

  // Signing in with a provider (OIDC)
  /** A password can't start a session or create an account on this server. */
  PASSWORD_SIGN_IN_OFF = 'PASSWORD_SIGN_IN_OFF',
  /** The request needs the account's password, and it has none. */
  NO_PASSWORD = 'NO_PASSWORD',
  /** No provider is switched on. */
  OIDC_OFF = 'OIDC_OFF',
  /** This sign-in attempt ran out or was used already: start again. */
  OIDC_FLOW_EXPIRED = 'OIDC_FLOW_EXPIRED',
  /** The provider could not be reached, or its answer was refused. */
  OIDC_PROVIDER_FAILED = 'OIDC_PROVIDER_FAILED',
  /** This person at the provider is linked to another account. */
  OIDC_ALREADY_LINKED = 'OIDC_ALREADY_LINKED',
  /** The person at the provider isn't linked to the signed-in account. */
  OIDC_NOT_LINKED = 'OIDC_NOT_LINKED',
  /** The provider may only sign in accounts that exist already. */
  OIDC_NO_NEW_ACCOUNTS = 'OIDC_NO_NEW_ACCOUNTS',
  /** Another account has this username. */
  USERNAME_TAKEN = 'USERNAME_TAKEN',

  // Signing in with a code shown by a signed-in device
  /** This server has it switched off. */
  DEVICE_LINK_OFF = 'DEVICE_LINK_OFF',
  /** Another device used this code already. */
  DEVICE_LINK_USED = 'DEVICE_LINK_USED',
  /** The code ran out, was refused or closed, or never existed. */
  DEVICE_LINK_EXPIRED = 'DEVICE_LINK_EXPIRED',

  // Encrypted direct messages
  /** This server has encrypted direct messages switched off. */
  E2EE_OFF = 'E2EE_OFF',

  // Custom invite links
  /** Another community has this name, or it is reserved. */
  CUSTOM_LINK_TAKEN = 'CUSTOM_LINK_TAKEN',
  /** A custom link doesn't let anyone make an account on this server. */
  CUSTOM_LINK_NO_SIGN_UP = 'CUSTOM_LINK_NO_SIGN_UP',

  // Encrypted direct messages
  /** A sending key names older heads or another record than the DM has now. */
  E2EE_KEY_STALE = 'E2EE_KEY_STALE',
  /** This person already has the most device lists the server keeps. */
  E2EE_LISTS_FULL = 'E2EE_LISTS_FULL',
  /** Someone in the DM can't take part in an encrypted chat yet. */
  E2EE_PEOPLE_NOT_READY = 'E2EE_PEOPLE_NOT_READY',
  /** The DM's on/off records went on differently; the body has them all. */
  E2EE_CHANGE_STALE = 'E2EE_CHANGE_STALE',
  /** A record's signing device is on no list of its person. */
  E2EE_SIGNER_UNKNOWN = 'E2EE_SIGNER_UNKNOWN',
  /** The most encryption changes a chat takes in a day are reached */
  E2EE_CHANGE_LIMIT = 'E2EE_CHANGE_LIMIT',
  /** The session does not stand on the device that writes: register again */
  E2EE_SESSION_NOT_ON_DEVICE = 'E2EE_SESSION_NOT_ON_DEVICE',
  /** The DM has the most on/off records the server keeps. */
  E2EE_CHANGES_FULL = 'E2EE_CHANGES_FULL',
  /** The chat is encrypted: it takes no readable content. */
  CHAT_ENCRYPTED = 'CHAT_ENCRYPTED',
  /** The chat was never encrypted: it takes no sealed content. */
  CHAT_NOT_ENCRYPTED = 'CHAT_NOT_ENCRYPTED',
  /** A sealed edit has an older revision than the stored message; the body has it. */
  E2EE_REVISION_STALE = 'E2EE_REVISION_STALE',
}

/**
 * The fields a REST error body or a socket `exception` payload adds for
 * clients. Other fields (`statusCode`, `message`, `error`, `status`, `cause`)
 * are what they always were. A socket validation failure is the exception: it
 * stays a plain array of class-validator errors, which old clients read.
 */
export interface ApiErrorFields {
  errorCode: ErrorCode;
  /** Whether a client may retry the same request automatically. */
  retryable: boolean;
  /**
   * How long until the same request can succeed, when the server knows. Also
   * set on some errors that are not retryable (TIMED_OUT), for display.
   */
  retryAfterMs?: number;
}
