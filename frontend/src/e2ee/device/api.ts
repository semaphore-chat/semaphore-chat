/**
 * The server routes the device engine calls, each answered with a value or
 * with the status and code of the refusal. Status null: no answer at all.
 */
import {
  authControllerGetSessions,
  authControllerRevokeSession,
  e2EeControllerAddEntries,
  e2EeControllerCreateList,
  e2EeControllerGetLists,
  e2EeControllerGetMe,
  e2EeControllerRegisterDevice,
  e2EeKeysControllerGetHandover,
  e2EeKeysControllerDeleteSeal,
  e2EeKeysControllerGetKeys,
  e2EeKeysControllerGetMissingKeys,
  e2EeKeysControllerPostKeys,
  e2EeKeysControllerPostSeals,
  e2EeKeysControllerPutHandover,
  e2EeRecordsControllerGetRecords,
  e2EeRecordsControllerPostRecords,
} from '../../api-client/sdk.gen';
import type {
  AddEeListEntriesDto,
  DmEncryptionDto,
  EeDeviceListDto,
  EeKeyDto,
  EeKeyHeaderDto,
  EeKeyRefSealDto,
  EeKeyStoredDto,
  EeMeResponseDto,
  PostEeKeyDto,
  RegisterEeDeviceDto,
  SessionInfoDto,
} from '../../api-client/types.gen';
import { getAccessToken } from '../../utils/tokenService';

export type Reply<T> =
  | { readonly ok: true; readonly value: T }
  | {
      readonly ok: false;
      readonly status: number | null;
      readonly code: string | null;
      /** What the server said with a refusal, parsed; on the chat routes only. */
      readonly body?: unknown;
      /** How long a 429 asks to wait. */
      readonly retryAfterMs?: number;
    };

/** What a person shows to start over: the password, or a sign-in at the provider. */
export type ListProof =
  | { readonly password: string }
  | { readonly oidcFlow: string; readonly proofNonce: string };

export interface DeviceApi {
  me(): Promise<Reply<EeMeResponseDto>>;
  lists(userId: string): Promise<Reply<EeDeviceListDto[]>>;
  register(body: RegisterEeDeviceDto): Promise<Reply<unknown>>;
  /** `proof`: for a list that replaces one. */
  createList(entries: string, proof?: ListProof): Promise<Reply<unknown>>;
  addEntries(userId: string, body: AddEeListEntriesDto): Promise<Reply<unknown>>;
  getNote(device: string): Promise<Reply<{ note: string }>>;
  putNote(device: string, note: string): Promise<Reply<unknown>>;
  /** Keys another own device can open and `device` can't yet, newest first. */
  missingKeys(device: string, before: string | undefined, limit: number): Promise<Reply<EeKeyHeaderDto[]>>;
  /** At most 100 refs. */
  keys(refs: string[]): Promise<Reply<EeKeyDto[]>>;
  postSeals(device: string, seals: EeKeyRefSealDto[]): Promise<Reply<unknown>>;
  /** The sessions that are still signed in. */
  sessions(): Promise<Reply<SessionInfoDto[]>>;
  endSession(sessionId: string): Promise<Reply<unknown>>;
  /** The on/off records of a chat, from number 1. */
  records(chat: string): Promise<Reply<DmEncryptionDto>>;
  /** One new record, or several the server lost, oldest first. */
  postRecords(chat: string, records: string[]): Promise<Reply<DmEncryptionDto>>;
  postKey(body: PostEeKeyDto): Promise<Reply<EeKeyStoredDto>>;
  /** This device's seal of a key, to be made again. */
  deleteSeal(keyRef: string, device: string): Promise<Reply<void>>;
}

/** How long the server asks to be left alone, by any of its limits' headers; null if it doesn't. */
export function retryAfterMs(response: Response | undefined): number | null {
  const after = Number(
    response?.headers?.get('retry-after') ??
      response?.headers?.get('retry-after-short') ??
      response?.headers?.get('retry-after-medium') ??
      response?.headers?.get('retry-after-long') ??
      NaN,
  );
  return Number.isFinite(after) ? after * 1000 : null;
}

/** The user and session of the access token this tab holds. */
export function tokenSession(): { user: string; session: string } | null {
  const token = getAccessToken();
  if (!token) return null;
  try {
    const payload = JSON.parse(atob(token.split('.')[1].replace(/-/g, '+').replace(/_/g, '/'))) as {
      sub?: unknown;
      sid?: unknown;
    };
    return typeof payload.sub === 'string' && typeof payload.sid === 'string'
      ? { user: payload.sub, session: payload.sid }
      : null;
  } catch {
    return null;
  }
}

type SdkResult = { data?: unknown; error?: unknown; response?: Response };

/**
 * `userId` is whose keys the engine holds: nothing is sent with the token of
 * another account.
 */
export function deviceApi(userId: string): DeviceApi {
  async function call<T>(send: () => Promise<SdkResult>, withBody = false): Promise<Reply<T>> {
    if (tokenSession()?.user !== userId) return { ok: false, status: null, code: null };
    try {
      const { data, error, response } = await send();
      if (response?.ok) return { ok: true, value: data as T };
      const code = (error as { errorCode?: unknown } | undefined)?.errorCode;
      const after = response?.status === 429 ? retryAfterMs(response) : null;
      return {
        ok: false,
        status: response?.status ?? null,
        code: typeof code === 'string' ? code : null,
        ...(withBody ? { body: error } : {}),
        ...(after === null ? {} : { retryAfterMs: after }),
      };
    } catch {
      return { ok: false, status: null, code: null };
    }
  }
  return {
    me: () => call(() => e2EeControllerGetMe()),
    lists: (id) => call(() => e2EeControllerGetLists({ query: { userIds: [id] } })),
    register: (body) => call(() => e2EeControllerRegisterDevice({ body })),
    createList: (entries, proof) => call(() => e2EeControllerCreateList({ body: { entries, ...proof } })),
    addEntries: (id, body) =>
      call(() => e2EeControllerAddEntries({ path: { userId: id }, body })),
    getNote: (deviceId) => call(() => e2EeKeysControllerGetHandover({ path: { deviceId } })),
    putNote: (deviceId, note) =>
      call(() => e2EeKeysControllerPutHandover({ path: { deviceId }, body: { note } })),
    missingKeys: (device, before, limit) =>
      call(() =>
        e2EeKeysControllerGetMissingKeys({
          query: { device, limit, ...(before === undefined ? {} : { before }) },
        }),
      ),
    keys: (refs) => call(() => e2EeKeysControllerGetKeys({ query: { refs } })),
    postSeals: (device, seals) => call(() => e2EeKeysControllerPostSeals({ body: { device, seals } })),
    sessions: () => call(() => authControllerGetSessions()),
    endSession: (sessionId) => call(() => authControllerRevokeSession({ path: { sessionId } })),
    records: (id) => call(() => e2EeRecordsControllerGetRecords({ path: { id } }), true),
    postRecords: (id, records) =>
      call(() => e2EeRecordsControllerPostRecords({ path: { id }, body: { records } }), true),
    postKey: (body) => call(() => e2EeKeysControllerPostKeys({ body }), true),
    deleteSeal: (keyRef, device) =>
      call(() => e2EeKeysControllerDeleteSeal({ path: { keyRef }, query: { device } })),
  };
}
