/**
 * The `native` block of `userData/settings.json`: what the native desktop app
 * reads on its first run (native/crates/semaphore-app/src/electron_import.rs),
 * so someone moving to it doesn't start from nothing.
 *
 * The renderer is untrusted input. Only the fields below are copied, each one
 * checked on its own, so nothing else (a token, a password, anything of the
 * session) can end up in the file. The sign-in is deliberately not carried
 * over: two apps sharing one refresh token would sign each other out.
 */

/**
 * What the renderer sends. Mirrored in `src/types/electron-api.ts`: a file here
 * must not import from `src/` (it would move tsc's output out of `electron/dist`).
 */
export interface NativeHandover {
  server?: { url: string; name?: string };
  /** Percent (0-200) by user id. */
  userVolumes?: Record<string, number>;
  screenShareVolumes?: Record<string, number>;
  voice?: {
    echoCancellation?: boolean;
    noiseSuppression?: boolean;
    autoGainControl?: boolean;
    inputMode?: 'voice_activity' | 'push_to_talk';
    /** 0-100. */
    voiceActivityThreshold?: number;
    /** A `KeyboardEvent.code`. */
    pushToTalkKey?: string;
    micQuality?: 'standard' | 'high' | 'music';
  };
}

export const NATIVE_HANDOVER_VERSION = 1;

/**
 * Entries kept per volume list. Native reads at most 64 KiB of the file (older
 * builds refuse a bigger one outright), and two full lists stay well under it.
 */
export const MAX_VOLUME_ENTRIES = 200;
const MAX_SERVER_URL = 2048;
const MAX_SERVER_NAME = 100;

export type NativeBlock = NativeHandover & { version: number };

function asObject(value: unknown): Record<string, unknown> | null {
  return value && typeof value === 'object' && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

function isIntegerIn(value: unknown, max: number): value is number {
  return typeof value === 'number' && Number.isInteger(value) && value >= 0 && value <= max;
}

/** An http(s) origin with no user name, path, query or fragment: all native can connect to. */
function serverUrl(value: unknown): string | null {
  if (typeof value !== 'string' || value.length > MAX_SERVER_URL) return null;
  let url: URL;
  try {
    url = new URL(value);
  } catch {
    return null;
  }
  if (url.protocol !== 'https:' && url.protocol !== 'http:') return null;
  if (url.username || url.password || url.pathname !== '/' || url.search || url.hash) return null;
  return url.origin;
}

function server(value: unknown): NativeHandover['server'] {
  const object = asObject(value);
  const url = serverUrl(object?.url);
  if (!object || !url) return undefined;
  // Cut by code point: half an emoji would leave a lone surrogate.
  const name =
    typeof object.name === 'string'
      ? Array.from(object.name.trim()).slice(0, MAX_SERVER_NAME).join('')
      : '';
  return name ? { url, name } : { url };
}

/** Percent volumes by user id. The id pattern also keeps out anything token-shaped (JWTs have dots). */
function volumes(value: unknown): Record<string, number> | undefined {
  const entries = Object.entries(asObject(value) ?? {})
    .filter(([id, percent]) => /^[A-Za-z0-9_-]{1,64}$/.test(id) && isIntegerIn(percent, 200))
    .slice(0, MAX_VOLUME_ENTRIES);
  return entries.length ? (Object.fromEntries(entries) as Record<string, number>) : undefined;
}

function voice(value: unknown): NativeHandover['voice'] {
  const object = asObject(value);
  if (!object) return undefined;
  const result: NonNullable<NativeHandover['voice']> = {};
  for (const key of ['echoCancellation', 'noiseSuppression', 'autoGainControl'] as const) {
    const flag = object[key];
    if (typeof flag === 'boolean') result[key] = flag;
  }
  const { inputMode, voiceActivityThreshold, pushToTalkKey, micQuality } = object;
  if (inputMode === 'voice_activity' || inputMode === 'push_to_talk') result.inputMode = inputMode;
  if (isIntegerIn(voiceActivityThreshold, 100)) result.voiceActivityThreshold = voiceActivityThreshold;
  // A `KeyboardEvent.code`; native maps it to its own key names.
  if (typeof pushToTalkKey === 'string' && /^[A-Za-z0-9]{1,32}$/.test(pushToTalkKey)) {
    result.pushToTalkKey = pushToTalkKey;
  }
  if (micQuality === 'standard' || micQuality === 'high' || micQuality === 'music') {
    result.micQuality = micQuality;
  }
  return Object.keys(result).length ? result : undefined;
}

/** The block for what the renderer sent, or null when it sent no object at all. */
export function buildNativeBlock(input: unknown): NativeBlock | null {
  const object = asObject(input);
  if (!object) return null;
  const block: NativeBlock = { version: NATIVE_HANDOVER_VERSION };
  const parts = {
    server: server(object.server),
    userVolumes: volumes(object.userVolumes),
    screenShareVolumes: volumes(object.screenShareVolumes),
    voice: voice(object.voice),
  };
  return Object.assign(
    block,
    Object.fromEntries(Object.entries(parts).filter(([, part]) => part !== undefined)),
  );
}

/** `settings.json` with the block replaced and every other setting kept. */
export function withNativeBlock<T extends object>(settings: T, input: unknown): T & { native?: NativeBlock } {
  const native = buildNativeBlock(input);
  return native ? { ...settings, native } : settings;
}
