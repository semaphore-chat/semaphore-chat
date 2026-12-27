import {
  BadRequestException,
  ConflictException,
  Injectable,
  Logger,
  NotFoundException,
} from '@nestjs/common';
import {
  e2ee,
  ServerEvents,
  type EeDevicePayload,
} from '@semaphore-chat/shared';
import { E2eeDeviceStatus, Prisma } from '@prisma/client';
import { DatabaseService } from '@/database/database.service';
import { InstanceService } from '@/instance/instance.service';
import { AuthService } from '@/auth/auth.service';
import { SessionRevocationService } from '@/auth/session-revocation.service';
import { OidcApprovalService } from '@/oidc/oidc-approval.service';
import { proveItsYou } from '@/auth/prove-its-you';
import { WebsocketService } from '@/websocket/websocket.service';
import { RoomName } from '@/common/utils/room-name.util';
import {
  lockNewestE2eeList,
  lockUserForE2ee,
  type LockedE2eeListRow,
} from './e2ee-lock.util';
import {
  E2EE_GENERATION_AHEAD_SECONDS,
  E2EE_MAX_ALL_LISTS_BYTES,
  E2EE_MAX_LISTS,
  E2EE_MAX_WAITING_DEVICES,
  type EeDeviceStatusValue,
} from './e2ee.constants';
import {
  AddEeListEntriesDto,
  CreateEeListDto,
  EeDeviceDto,
  EeDeviceListDto,
  EeListHeadDto,
  EeMeResponseDto,
  RegisterEeDeviceDto,
} from './e2ee.dto';
import {
  e2eeOffException,
  listConflictException,
  listsFullException,
} from './e2ee.errors';

const SUITE_DEVICE = 1;
const ROLE_APP = 1;
const WAITING_DEVICE_AGE_MS = 24 * 60 * 60 * 1000;

const STATUS_VALUES: Record<E2eeDeviceStatus, EeDeviceStatusValue> = {
  [E2eeDeviceStatus.WAITING]: 'waiting',
  [E2eeDeviceStatus.LISTED]: 'listed',
  [E2eeDeviceStatus.REMOVED]: 'removed',
  [E2eeDeviceStatus.REPLACED]: 'replaced',
};

interface DeviceRow {
  id: string;
  userId: string;
  role: number;
  signKey: Uint8Array;
  sealKey: Uint8Array;
  consent: Uint8Array | null;
  status: E2eeDeviceStatus;
  sessionId: string | null;
  lastUsedAt: Date | null;
  createdAt: Date;
}

interface ParsedEntry {
  kind: number;
  role: number;
  subjectSign: Uint8Array;
  subjectSeal: Uint8Array;
  consent: Uint8Array | null;
}

interface DeviceState {
  role: number;
  signKey: Uint8Array<ArrayBuffer>;
  sealKey: Uint8Array<ArrayBuffer>;
  consent: Uint8Array | null;
  status: E2eeDeviceStatus;
}

interface DeviceTransitions {
  addedDeviceIds: string[];
  /** Sessions of removed devices: their tokens are still to be deleted. */
  removedSessionIds: string[];
  /** Removed app devices for which no session was known. */
  sessionUnknown: string[];
}

interface ListWriteOutcome {
  head: EeListHeadDto;
  changed: boolean;
  addedDeviceIds: string[];
  /** Sessions whose tokens went with the change. */
  endedSessionIds: string[];
  sessionUnknown: string[];
}

function listToDto(row: {
  userId: string;
  generation: bigint;
  number: bigint;
  entries: Uint8Array;
  head: Uint8Array;
  identity: Uint8Array;
}): EeDeviceListDto {
  return {
    userId: row.userId,
    generation: Number(row.generation),
    number: Number(row.number),
    entries: e2ee.bytesToBase64Url(row.entries),
    head: e2ee.bytesToBase64Url(row.head),
    identity: e2ee.bytesToBase64Url(row.identity),
  };
}

function listCreateData(userId: string, list: e2ee.DeviceList) {
  return {
    userId,
    generation: BigInt(list.generation),
    entries: Uint8Array.from(list.bytes),
    number: BigInt(list.head.number),
    head: Uint8Array.from(e2ee.headBytes(list.head)),
    identity: Uint8Array.from(list.identity),
  };
}

function deviceToDto(row: DeviceRow): EeDeviceDto {
  return {
    id: row.id,
    userId: row.userId,
    role: row.role,
    signKey: e2ee.bytesToBase64Url(row.signKey),
    sealKey: e2ee.bytesToBase64Url(row.sealKey),
    consent: row.consent ? e2ee.bytesToBase64Url(row.consent) : null,
    status: STATUS_VALUES[row.status],
    sessionId: row.sessionId,
    lastUsedAt: row.lastUsedAt ? row.lastUsedAt.toISOString() : null,
  };
}

/** The outcome of a write that found everything stored already. */
function unchanged(userId: string, list: e2ee.DeviceList): ListWriteOutcome {
  return {
    head: listHeadDto(userId, list),
    changed: false,
    addedDeviceIds: [],
    endedSessionIds: [],
    sessionUnknown: [],
  };
}

/**
 * Role and seal key of the last entry about this sign key; null if the list
 * never held it.
 */
function lastEntryOf(
  list: e2ee.DeviceList,
  signKey: Uint8Array,
): { role: number; seal: Uint8Array } | null {
  for (let number = list.entries.length; number > 0; number--) {
    const parsed = parseEntry(list.entries[number - 1].bytes);
    if (e2ee.equal(parsed.subjectSign, signKey)) {
      return { role: parsed.role === 2 ? 2 : 1, seal: parsed.subjectSeal };
    }
  }
  return null;
}

function listHeadDto(userId: string, list: e2ee.DeviceList): EeListHeadDto {
  return {
    userId,
    generation: list.head.generation,
    number: list.head.number,
    head: e2ee.bytesToBase64Url(e2ee.headBytes(list.head)),
  };
}

function decodeBase64Url(value: string, field: string): Uint8Array {
  const bytes = e2ee.base64UrlToBytes(value);
  if (bytes === null) {
    throw new BadRequestException(`${field} is not valid base64url`);
  }
  return bytes;
}

function userIdBytes(userId: string): e2ee.UserId {
  const bytes = e2ee.userIdFromUuid(userId);
  if (bytes === null) throw new BadRequestException('Not a user id');
  return bytes;
}

function checkSignKeyBytes(bytes: Uint8Array, field: string): e2ee.SignKey {
  const checked = e2ee.checkSignKey(bytes);
  if (!checked.ok) {
    throw new BadRequestException(
      `${field} is not a valid sign key: ${checked.reason}`,
    );
  }
  return checked.key;
}

function checkSealKeyBytes(bytes: Uint8Array, field: string): e2ee.SealKey {
  const checked = e2ee.checkSealKey(bytes);
  if (!checked.ok) {
    throw new BadRequestException(
      `${field} is not a valid seal key: ${checked.reason}`,
    );
  }
  return checked.key;
}

/**
 * Fields of one entry after the shared reader accepted the list. The offsets
 * are the entry layout: kind 3, role 4, subject sign key 46..78,
 * subject seal key 78..110, add consent 142..206.
 */
function parseEntry(raw: Uint8Array): ParsedEntry {
  const kind = raw[3];
  return {
    kind,
    role: raw[4],
    subjectSign: raw.subarray(46, 78),
    subjectSeal: raw.subarray(78, 110),
    consent: kind === 2 ? raw.subarray(142, 206) : null,
  };
}

function listRefusalMessage(refusal: e2ee.ListRefusal): string {
  if (refusal.outcome === 'tooNew') {
    return 'This device list uses a newer version of the format';
  }
  return `This device list is damaged: ${refusal.reason}`;
}

@Injectable()
export class E2eeService {
  private readonly logger = new Logger(E2eeService.name);

  constructor(
    private readonly databaseService: DatabaseService,
    private readonly instanceService: InstanceService,
    private readonly authService: AuthService,
    private readonly oidcApprovalService: OidcApprovalService,
    private readonly websocketService: WebsocketService,
    private readonly sessionRevocationService: SessionRevocationService,
  ) {}

  /**
   * While an admin has it off nobody can start, and someone who has a device
   * list keeps every route: a lost device can still be removed.
   * @throws ForbiddenException (E2EE_OFF)
   */
  async assertAvailable(userId: string): Promise<void> {
    if ((await this.instanceService.getSettings()).encryptedDms) return;
    const list = await this.databaseService.e2eeDeviceList.findFirst({
      where: { userId },
      select: { id: true },
    });
    if (!list) throw e2eeOffException();
  }

  async getMe(userId: string, sessionId?: string): Promise<EeMeResponseDto> {
    const [lists, devices] = await Promise.all([
      this.databaseService.e2eeDeviceList.findMany({
        where: { userId },
        orderBy: { generation: 'asc' },
      }),
      this.databaseService.e2eeDevice.findMany({
        where: { userId },
        orderBy: { createdAt: 'asc' },
      }),
    ]);

    const now = new Date();
    if (sessionId) {
      await this.databaseService.e2eeDevice.updateMany({
        where: { userId, sessionId },
        data: { lastUsedAt: now },
      });
    }

    return {
      lists: lists.map(listToDto),
      devices: devices.map((row) =>
        deviceToDto(
          sessionId && row.sessionId === sessionId
            ? { ...row, lastUsedAt: now }
            : row,
        ),
      ),
      now: Math.floor(Date.now() / 1000),
      sealed: await this.anySealedTo(
        userId,
        devices.filter((row) => row.status === 'LISTED').map((row) => row.id),
      ),
    };
  }

  /**
   * Whether a key is sealed to one of these devices, the listed ones: what a
   * start over would lose. Seals of removed devices or an earlier list are none.
   */
  private async anySealedTo(
    userId: string,
    deviceIds: string[],
  ): Promise<boolean> {
    if (deviceIds.length === 0) return false;
    const found = await this.databaseService.e2eeSealedKey.findFirst({
      where: { userId, deviceId: { in: deviceIds } },
      select: { keyRef: true },
    });
    return found !== null;
  }

  async getLists(
    callerId: string,
    userIds: string[],
  ): Promise<EeDeviceListDto[]> {
    const wanted = [...new Set(userIds)];
    if (wanted.length === 0) return [];

    const allowed = new Set<string>();
    if (wanted.includes(callerId)) allowed.add(callerId);
    const others = wanted.filter((id) => id !== callerId);
    if (others.length > 0) {
      const shared = await this.sharedDmUsers(callerId, others);
      for (const id of shared) allowed.add(id);
      const gone = others.filter((id) => !shared.has(id));
      for (const id of await this.deletedDmWriters(callerId, gone)) {
        allowed.add(id);
      }
    }
    if (allowed.size === 0) return [];

    const rows = await this.databaseService.e2eeDeviceList.findMany({
      where: { userId: { in: [...allowed] } },
      orderBy: [{ userId: 'asc' }, { generation: 'asc' }],
    });
    return rows.map(listToDto);
  }

  async registerDevice(
    userId: string,
    sessionId: string,
    dto: RegisterEeDeviceDto,
  ): Promise<EeDeviceDto> {
    const signKey = checkSignKeyBytes(
      decodeBase64Url(dto.signKey, 'signKey'),
      'signKey',
    );
    const sealKey = checkSealKeyBytes(
      decodeBase64Url(dto.sealKey, 'sealKey'),
      'sealKey',
    );
    // The recovery key is on lists only; it is never a device in a session
    const role = ROLE_APP;
    const consentBytes =
      dto.consent === undefined
        ? null
        : decodeBase64Url(dto.consent, 'consent');
    await this.verifySessionProof(
      userIdBytes(userId),
      sessionId,
      role,
      signKey,
      sealKey,
      decodeBase64Url(dto.proof, 'proof'),
    );
    const deviceIdBytes = await e2ee.deviceId(signKey);
    const deviceId = e2ee.bytesToUuid(deviceIdBytes);
    if (deviceId === null) throw new Error('device id is not 16 bytes');

    const user = userIdBytes(userId);
    const checked = await this.readNewestList(userId);

    const outcome = await this.databaseService.$transaction(async (tx) => {
      if (!(await lockUserForE2ee(tx, userId))) {
        throw new NotFoundException('User not found');
      }
      const listRow = await lockNewestE2eeList(tx, userId);
      const stored = listRow
        ? await this.lockedList(user, listRow, checked)
        : null;
      const existing = await tx.e2eeDevice.findUnique({
        where: { userId_id: { userId, id: deviceId } },
      });

      const active = stored?.active.find((entry) =>
        e2ee.equal(entry.sign, signKey),
      );
      // What the list, or else the row of a listed device, says these are
      const last = stored ? lastEntryOf(stored, signKey) : null;
      const known = active
        ? {
            role: active.role === 'recovery' ? 2 : 1,
            seal: active.seal as Uint8Array,
          }
        : (last ??
          (existing && existing.status !== E2eeDeviceStatus.WAITING
            ? { role: existing.role, seal: existing.sealKey }
            : null));
      if (known && (known.role !== role || !e2ee.equal(known.seal, sealKey))) {
        throw new ConflictException(
          'This device has other keys or another role',
        );
      }

      let status: E2eeDeviceStatus = E2eeDeviceStatus.WAITING;
      if (stored !== null) {
        if (active) status = E2eeDeviceStatus.LISTED;
        // On the list once and no longer: removed, whatever the row says
        else if (last) status = E2eeDeviceStatus.REMOVED;
        else if (existing) status = existing.status;
        if (!active && status === E2eeDeviceStatus.LISTED) {
          status = E2eeDeviceStatus.WAITING;
        }
      }

      let consent: Uint8Array | null = null;
      if (stored !== null) {
        const optional =
          status === E2eeDeviceStatus.LISTED ||
          status === E2eeDeviceStatus.REPLACED;
        if (consentBytes === null && !optional) {
          throw new BadRequestException('Consent is needed for this list');
        }
        if (consentBytes !== null) {
          await this.verifyConsent(
            user,
            stored.identity,
            role,
            signKey,
            sealKey,
            consentBytes,
          );
        }
        if (status === E2eeDeviceStatus.REPLACED) {
          consent = existing?.consent ?? null;
        } else {
          consent = consentBytes ?? existing?.consent ?? null;
        }
      }

      // A session stands on one device row
      const others = { userId, sessionId, id: { not: deviceId } };
      await tx.e2eeDevice.deleteMany({
        where: { ...others, status: E2eeDeviceStatus.WAITING },
      });
      await tx.e2eeDevice.updateMany({
        where: others,
        data: { sessionId: null },
      });

      if (
        status === E2eeDeviceStatus.WAITING &&
        existing?.status !== E2eeDeviceStatus.WAITING &&
        (await tx.e2eeDevice.count({
          where: { userId, status: E2eeDeviceStatus.WAITING },
        })) >= E2EE_MAX_WAITING_DEVICES
      ) {
        throw new ConflictException('Too many devices are waiting');
      }

      const row = await this.upsertDevice(tx, existing, {
        id: deviceId,
        userId,
        role,
        signKey,
        sealKey,
        consent,
        status,
        sessionId,
        lastUsedAt: new Date(),
      });
      const waiting =
        stored !== null &&
        status === E2eeDeviceStatus.WAITING &&
        (existing?.status !== E2eeDeviceStatus.WAITING ||
          existing.sessionId !== sessionId ||
          existing.consent === null);
      return { device: row, waiting };
    });

    if (outcome.waiting) {
      this.emitDeviceEvent(userId, ServerEvents.E2EE_DEVICE_WAITING, deviceId);
    }
    this.logger.log(
      `Device ${deviceId} for user ${userId} is ${deviceToDto(outcome.device).status}`,
    );
    return deviceToDto(outcome.device);
  }

  async createList(
    userId: string,
    sessionId: string,
    dto: CreateEeListDto,
  ): Promise<EeListHeadDto> {
    const bytes = decodeBase64Url(dto.entries, 'entries');
    const user = userIdBytes(userId);
    const candidate = await this.readCandidateList(user, bytes);
    if (
      candidate.generation >
      Math.floor(Date.now() / 1000) + E2EE_GENERATION_AHEAD_SECONDS
    ) {
      throw new BadRequestException(
        'The list generation is more than a day ahead of the server clock',
      );
    }

    const known = await this.readNewestList(userId);
    if (known) {
      // A repeat answers without waiting for the lock
      const { result } = e2ee.compareLists(known, candidate);
      if (result === 'Same' || result === 'Shorter') {
        return { ...listHeadDto(userId, known), sessionUnknown: [] };
      }
    }
    const needsProof =
      known !== null && candidate.generation > known.generation;
    if (needsProof) {
      await this.proveListIdentity(userId, sessionId, dto);
    }

    const outcome = await this.databaseService.$transaction(async (tx) => {
      if (!(await lockUserForE2ee(tx, userId))) {
        throw new NotFoundException('User not found');
      }
      const listRow = await lockNewestE2eeList(tx, userId);
      const stored = listRow
        ? await this.lockedList(user, listRow, known)
        : null;

      if (stored !== null && candidate.generation < stored.generation) {
        return this.storeOlderList(tx, userId, sessionId, stored, candidate);
      }

      if (stored !== null) {
        switch (e2ee.compareLists(stored, candidate).result) {
          case 'Same':
          case 'Shorter':
            return unchanged(userId, stored);
          case 'Longer': {
            // The candidate was checked whole and begins with the stored list
            await this.updateList(tx, listRow!.id, candidate);
            return this.listChanged(
              tx,
              userId,
              candidate,
              await this.applyEntries(
                tx,
                userId,
                candidate.entries.slice(stored.entries.length),
              ),
            );
          }
          case 'StartedOver':
            if (!needsProof) {
              throw new BadRequestException(
                'A new device list needs your password or a recent provider sign-in',
              );
            }
            break;
          case 'Fork':
          case 'Old':
            throw listConflictException(userId, stored.generation, stored.head);
          case 'DifferentUsers':
            throw new BadRequestException('Not this user');
        }
      }

      await tx.e2eeDeviceList.create({
        data: listCreateData(userId, candidate),
      });
      const startedOver = stored !== null;
      const transitions = await this.applyEntries(
        tx,
        userId,
        candidate.entries,
        { replacing: startedOver },
      );
      return this.listChanged(
        tx,
        userId,
        candidate,
        transitions,
        startedOver ? sessionId : undefined,
      );
    });

    await this.afterListWrite(userId, outcome);
    return { ...outcome.head, sessionUnknown: outcome.sessionUnknown };
  }

  async addEntries(
    callerId: string,
    targetUserId: string,
    dto: AddEeListEntriesDto,
  ): Promise<EeListHeadDto> {
    if (callerId !== targetUserId) {
      const shared = await this.sharedDmUsers(callerId, [targetUserId]);
      if (!shared.has(targetUserId)) {
        throw new NotFoundException('No device list for this user');
      }
    }

    const decoded = dto.entries.map((entry, index) =>
      decodeBase64Url(entry, `entries[${index}]`),
    );
    if (decoded.length > 0 && dto.from > 0xffffffff - decoded.length + 1) {
      throw new BadRequestException('The entry numbers go past 32 bits');
    }

    const user = userIdBytes(targetUserId);
    const known = await this.readNewestList(targetUserId);
    if (!known) throw new NotFoundException('No device list for this user');
    const checked = await this.planEntries(targetUserId, known, dto, decoded);
    // A repeat answers without waiting for the lock
    const outcome = !checked
      ? unchanged(targetUserId, known)
      : await this.databaseService.$transaction(async (tx) => {
          if (!(await lockUserForE2ee(tx, targetUserId))) {
            throw new NotFoundException('No device list for this user');
          }
          const listRow = await lockNewestE2eeList(tx, targetUserId);
          if (!listRow) {
            throw new NotFoundException('No device list for this user');
          }
          const stored = await this.lockedList(user, listRow, known);
          const plan =
            stored === known
              ? checked
              : await this.planEntries(targetUserId, stored, dto, decoded);
          if (!plan) return unchanged(targetUserId, stored);
          await this.updateList(tx, listRow.id, plan.continued);
          return this.listChanged(
            tx,
            targetUserId,
            plan.continued,
            await this.applyEntries(
              tx,
              targetUserId,
              plan.continued.entries.slice(stored.entries.length),
            ),
          );
        });

    await this.afterListWrite(targetUserId, outcome);
    // Whose sessions are unknown is for the owner alone
    return callerId === targetUserId
      ? { ...outcome.head, sessionUnknown: outcome.sessionUnknown }
      : outcome.head;
  }

  /**
   * A waiting device whose session is gone is dropped after a day. A session
   * is gone when it has no live refresh token (or none was recorded). Called
   * by the daily clean-up.
   */
  async cleanWaitingDevices(): Promise<number> {
    const cutoff = new Date(Date.now() - WAITING_DEVICE_AGE_MS);
    const old = {
      status: E2eeDeviceStatus.WAITING,
      OR: [{ lastUsedAt: null }, { lastUsedAt: { lt: cutoff } }],
    };
    const candidates = await this.databaseService.e2eeDevice.findMany({
      where: old,
      select: { id: true, userId: true, sessionId: true },
    });
    if (candidates.length === 0) return 0;

    const withSession = candidates.filter(
      (row): row is typeof row & { sessionId: string } =>
        row.sessionId !== null,
    );
    const live = new Set<string>();
    if (withSession.length > 0) {
      const sessions = await this.databaseService.refreshToken.findMany({
        where: {
          userId: { in: [...new Set(withSession.map((row) => row.userId))] },
          familyId: {
            in: [...new Set(withSession.map((row) => row.sessionId))],
          },
          consumed: false,
          expiresAt: { gt: new Date() },
        },
        select: { userId: true, familyId: true },
      });
      for (const row of sessions) {
        if (row.familyId) live.add(`${row.userId}:${row.familyId}`);
      }
    }

    const drop = candidates
      .filter(
        (row) =>
          row.sessionId === null || !live.has(`${row.userId}:${row.sessionId}`),
      )
      .map(({ userId, id }) => ({ userId, id }));
    if (drop.length === 0) return 0;
    // The age again: a device may have registered since it was read
    await this.databaseService.e2eeDevice.deleteMany({
      where: { AND: [old, { OR: drop }] },
    });
    this.logger.log(
      `Dropped ${drop.length} waiting device(s) whose session is gone`,
    );
    return drop.length;
  }

  /**
   * Store a list older than the newest, or extend its stored row. Only a
   * session with a listed app device may; any other gets the conflict with the
   * newest head. It changes no device rows, sessions, handover notes or
   * events; the answer stays the newest list's head.
   *
   * The stored bytes are compared, not read again: both sides are whole lists,
   * read from the start, where each entry begins with its own length. So one
   * that is a byte prefix of the other ends on one of its entry borders.
   */
  private async storeOlderList(
    tx: Prisma.TransactionClient,
    userId: string,
    sessionId: string,
    newest: e2ee.DeviceList,
    candidate: e2ee.DeviceList,
  ): Promise<ListWriteOutcome> {
    const device = await tx.e2eeDevice.findFirst({
      where: {
        userId,
        sessionId,
        role: ROLE_APP,
        status: E2eeDeviceStatus.LISTED,
      },
      select: { id: true },
    });
    if (!device) {
      throw listConflictException(userId, newest.generation, newest.head);
    }

    const row = await tx.e2eeDeviceList.findUnique({
      where: {
        userId_generation: {
          userId,
          generation: BigInt(candidate.generation),
        },
      },
    });
    if (!row) {
      const kept = await tx.e2eeDeviceList.count({ where: { userId } });
      if (kept >= E2EE_MAX_LISTS) throw listsFullException();
      await this.requireListBytes(tx, userId, candidate.bytes.length);
      await tx.e2eeDeviceList.create({
        data: listCreateData(userId, candidate),
      });
      return unchanged(userId, newest);
    }
    const shared = Math.min(row.entries.length, candidate.bytes.length);
    if (
      !e2ee.equal(
        row.entries.subarray(0, shared),
        candidate.bytes.subarray(0, shared),
      )
    ) {
      throw listConflictException(
        userId,
        Number(row.generation),
        e2ee.readHead(row.head)!,
      );
    }
    const added = candidate.bytes.length - row.entries.length;
    if (added > 0) {
      await this.requireListBytes(tx, userId, added);
      await this.updateList(tx, row.id, candidate);
    }
    return unchanged(userId, newest);
  }

  /** @throws ConflictException if `added` more list bytes are too many */
  private async requireListBytes(
    tx: Prisma.TransactionClient,
    userId: string,
    added: number,
  ): Promise<void> {
    const [{ total }] = await tx.$queryRaw<{ total: bigint }[]>`
      SELECT COALESCE(SUM(octet_length("entries")), 0)::bigint AS total
      FROM "E2eeDeviceList"
      WHERE "userId" = ${userId}`;
    if (Number(total) + added > E2EE_MAX_ALL_LISTS_BYTES) {
      throw listsFullException();
    }
  }

  private async updateList(
    tx: Prisma.TransactionClient,
    listId: string,
    list: e2ee.DeviceList,
  ): Promise<void> {
    await tx.e2eeDeviceList.update({
      where: { id: listId },
      data: {
        entries: Uint8Array.from(list.bytes),
        number: BigInt(list.head.number),
        head: Uint8Array.from(e2ee.headBytes(list.head)),
      },
    });
  }

  /**
   * End the sessions a list change ends, in its transaction: those of removed
   * devices and, after starting over, all but the caller's.
   */
  private async listChanged(
    tx: Prisma.TransactionClient,
    userId: string,
    list: e2ee.DeviceList,
    transitions: DeviceTransitions,
    keepOnlySessionId?: string,
  ): Promise<ListWriteOutcome> {
    const ended = [...transitions.removedSessionIds];
    for (const sessionId of transitions.removedSessionIds) {
      await this.authService.revokeSessionInTransaction(tx, userId, sessionId);
    }
    if (keepOnlySessionId !== undefined) {
      const current = await tx.refreshToken.findFirst({
        where: {
          userId,
          familyId: keepOnlySessionId,
          consumed: false,
          expiresAt: { gt: new Date() },
        },
        select: { id: true },
      });
      const { otherFamilyIds } =
        await this.authService.revokeAllOtherSessionsInTransaction(
          tx,
          userId,
          current?.id,
        );
      ended.push(...otherFamilyIds);
    }
    return {
      head: listHeadDto(userId, list),
      changed: true,
      addedDeviceIds: transitions.addedDeviceIds,
      endedSessionIds: ended,
      sessionUnknown: transitions.sessionUnknown,
    };
  }

  /**
   * What is left once the change is committed. Each step stands alone: a
   * failing one is logged and the others still run.
   */
  private async afterListWrite(
    userId: string,
    outcome: ListWriteOutcome,
  ): Promise<void> {
    if (!outcome.changed) return;
    const attempt = async (what: string, step: () => unknown) => {
      try {
        await step();
      } catch (error) {
        this.logger.warn(
          `Could not ${what} of user ${userId}: ${error instanceof Error ? error.message : 'unknown error'}`,
        );
      }
    };
    if (outcome.endedSessionIds.length > 0) {
      await attempt('revoke the access tokens of ended sessions', () =>
        this.sessionRevocationService.revokeSessions(
          userId,
          outcome.endedSessionIds,
          'SESSION_REVOKED',
        ),
      );
    }
    for (const deviceId of outcome.addedDeviceIds) {
      await attempt('announce an added device', () =>
        this.emitDeviceEvent(userId, ServerEvents.E2EE_DEVICE_ADDED, deviceId),
      );
    }
    await attempt('announce the changed list', () =>
      this.notifyListChanged(userId),
    );
    this.logger.log(
      `Device list of user ${userId} is at generation ${outcome.head.generation}, number ${outcome.head.number}`,
    );
  }

  /**
   * Tell the user's devices that a new one's handover note is there: it may
   * have stopped asking for it. The note is stored either way.
   */
  announceHandover(userId: string, deviceId: string): void {
    try {
      this.emitDeviceEvent(userId, ServerEvents.E2EE_DEVICE_ADDED, deviceId);
    } catch (error) {
      this.logger.warn(
        `Could not announce a handover note of user ${userId}: ${error instanceof Error ? error.message : 'unknown error'}`,
      );
    }
  }

  private emitDeviceEvent(
    userId: string,
    event:
      | typeof ServerEvents.E2EE_DEVICE_WAITING
      | typeof ServerEvents.E2EE_DEVICE_ADDED,
    deviceId: string,
  ): void {
    const payload: EeDevicePayload = { deviceId };
    this.websocketService.sendToRoom(RoomName.user(userId), event, payload);
  }

  private async notifyListChanged(userId: string): Promise<void> {
    const groups = await this.databaseService.directMessageGroupMember.findMany(
      {
        where: { userId },
        select: { groupId: true },
      },
    );
    const others = groups.length
      ? await this.databaseService.directMessageGroupMember.findMany({
          where: {
            groupId: { in: groups.map((group) => group.groupId) },
            userId: { not: userId },
          },
          select: { userId: true },
        })
      : [];
    // The person's own room too: their other devices show the list
    const rooms = [
      ...new Set([userId, ...others.map((member) => member.userId)]),
    ].map((id) => RoomName.user(id));
    this.websocketService.sendToRooms(rooms, ServerEvents.E2EE_LIST_CHANGED, {
      userId,
    });
  }

  private async sharedDmUsers(
    callerId: string,
    userIds: string[],
  ): Promise<Set<string>> {
    if (userIds.length === 0) return new Set();
    const groups = await this.databaseService.directMessageGroupMember.findMany(
      {
        where: { userId: callerId },
        select: { groupId: true },
      },
    );
    if (groups.length === 0) return new Set();
    const members =
      await this.databaseService.directMessageGroupMember.findMany({
        where: {
          groupId: { in: groups.map((group) => group.groupId) },
          userId: { in: userIds },
        },
        select: { userId: true },
      });
    return new Set(members.map((member) => member.userId));
  }

  /**
   * Of `userIds`, the deleted accounts that wrote a sealed message or a record
   * in a DM the caller is in: their lists are what those are checked against.
   */
  private async deletedDmWriters(
    callerId: string,
    userIds: string[],
  ): Promise<string[]> {
    if (userIds.length === 0) return [];
    const existing = await this.databaseService.user.findMany({
      where: { id: { in: userIds } },
      select: { id: true },
    });
    const found = new Set(existing.map((user) => user.id));
    const deleted = userIds.filter((id) => !found.has(id));
    if (deleted.length === 0) return [];
    const where = {
      userId: { in: deleted },
      directMessageGroup: { members: { some: { userId: callerId } } },
    };
    const [keys, records] = await Promise.all([
      this.databaseService.e2eeSendingKey.findMany({
        where,
        distinct: ['userId'],
        select: { userId: true },
      }),
      this.databaseService.dmEncryptionChange.findMany({
        where,
        distinct: ['userId'],
        select: { userId: true },
      }),
    ]);
    return [...keys, ...records].map((row) => row.userId);
  }

  private async proveListIdentity(
    userId: string,
    sessionId: string,
    dto: CreateEeListDto,
  ): Promise<void> {
    // A null is no value: the password check must not get one
    const password = dto.password ?? undefined;
    const oidcFlow = dto.oidcFlow ?? undefined;
    if (password === undefined && oidcFlow === undefined) {
      throw new BadRequestException(
        'A new device list needs your password or a recent provider sign-in',
      );
    }
    if (oidcFlow !== undefined && !dto.proofNonce) {
      throw new BadRequestException('proofNonce is required with oidcFlow');
    }
    await proveItsYou(
      {
        authService: this.authService,
        instanceService: this.instanceService,
        oidcApprovalService: this.oidcApprovalService,
      },
      { userId, sessionId },
      {
        password,
        oidcFlow,
        nonce: dto.proofNonce ?? '',
        purpose: 'e2eeList',
      },
    );
  }

  private async readCandidateList(
    user: e2ee.UserId,
    bytes: Uint8Array,
  ): Promise<e2ee.DeviceList> {
    const read = await e2ee.readList(user, bytes);
    if ('outcome' in read) {
      this.logger.warn(
        `New device list refused: ${read.outcome} at step ${read.step}: ${read.reason}`,
      );
      throw new BadRequestException(listRefusalMessage(read));
    }
    return read;
  }

  private async readStoredList(
    user: e2ee.UserId,
    bytes: Uint8Array,
  ): Promise<e2ee.DeviceList> {
    const read = await e2ee.readList(user, bytes);
    if ('outcome' in read) {
      this.logger.error(
        `Stored device list is damaged: step ${read.step}: ${read.reason}`,
      );
      throw new Error('Stored device list is damaged');
    }
    return read;
  }

  /** The person's newest list, read and checked without a lock. */
  private async readNewestList(
    userId: string,
  ): Promise<e2ee.DeviceList | null> {
    const row = await this.databaseService.e2eeDeviceList.findFirst({
      where: { userId },
      orderBy: { generation: 'desc' },
    });
    return row ? this.readStoredList(userIdBytes(userId), row.entries) : null;
  }

  /**
   * The locked row as a list: the one checked before the lock, unless the
   * head moved since. Checking every signature is too slow to hold a lock.
   */
  private async lockedList(
    user: e2ee.UserId,
    row: LockedE2eeListRow,
    checked: e2ee.DeviceList | null,
  ): Promise<e2ee.DeviceList> {
    return checked && e2ee.equal(e2ee.headBytes(checked.head), row.head)
      ? checked
      : this.readStoredList(user, row.entries);
  }

  /**
   * What adding these entries to the stored list gives; null if it holds them
   * all already.
   * @throws ConflictException or BadRequestException if they don't fit it
   */
  private async planEntries(
    userId: string,
    stored: e2ee.DeviceList,
    dto: AddEeListEntriesDto,
    decoded: Uint8Array[],
  ): Promise<{ continued: e2ee.DeviceList } | null> {
    const conflict = () =>
      listConflictException(userId, stored.generation, stored.head);
    const storedCount = stored.head.number;
    if (dto.generation !== stored.generation || dto.from > storedCount + 1) {
      throw conflict();
    }
    const overlap = Math.min(decoded.length, storedCount - dto.from + 1);
    for (let i = 0; i < overlap; i++) {
      const expected = stored.entry(dto.from + i);
      if (!expected || !e2ee.equal(expected, decoded[i])) throw conflict();
    }
    if (decoded.length <= overlap) return null;
    const continued = await this.continueStored(stored, decoded.slice(overlap));
    if ('outcome' in continued) {
      throw this.refusalException(userId, stored, continued);
    }
    return { continued };
  }

  private async continueStored(
    stored: e2ee.DeviceList,
    entries: Uint8Array[],
  ): Promise<e2ee.ListReadResult> {
    if (entries.length === 0) return stored;
    return e2ee.continueList(stored, e2ee.concat(...entries));
  }

  private refusalException(
    userId: string,
    stored: e2ee.DeviceList,
    refusal: e2ee.ListRefusal,
  ): ConflictException | BadRequestException {
    if (refusal.outcome === 'damaged' && refusal.step === 3) {
      return listConflictException(userId, stored.generation, stored.head);
    }
    this.logger.warn(
      `Device list entries refused for user ${userId}: ${refusal.outcome} at step ${refusal.step}: ${refusal.reason}`,
    );
    return new BadRequestException(listRefusalMessage(refusal));
  }

  private async verifySessionProof(
    user: e2ee.UserId,
    sessionId: string,
    role: 1 | 2,
    signKey: e2ee.SignKey,
    sealKey: e2ee.SealKey,
    proof: Uint8Array,
  ): Promise<void> {
    const body = e2ee.sessionProofBody(user, sessionId, role, signKey, sealKey);
    const result =
      body && (await e2ee.verifySignature(signKey, 'session', body, proof));
    if (!result?.ok) {
      throw new BadRequestException('The proof does not fit this session');
    }
  }

  private async verifyConsent(
    user: e2ee.UserId,
    identity: e2ee.Hash,
    role: number,
    signKey: e2ee.SignKey,
    sealKey: e2ee.SealKey,
    consent: Uint8Array,
  ): Promise<void> {
    const body = e2ee.concat(
      user,
      identity,
      new Uint8Array([role, SUITE_DEVICE]),
      signKey,
      sealKey,
    );
    const result = await e2ee.verifySignature(signKey, 'join', body, consent);
    if (!result.ok) {
      throw new BadRequestException('The consent does not fit this list');
    }
  }

  private async upsertDevice(
    tx: Prisma.TransactionClient,
    existing: DeviceRow | null,
    data: {
      id: string;
      userId: string;
      role: number;
      signKey: Uint8Array;
      sealKey: Uint8Array;
      consent: Uint8Array | null;
      status: E2eeDeviceStatus;
      sessionId: string;
      lastUsedAt: Date;
    },
  ): Promise<DeviceRow> {
    if (existing) {
      return tx.e2eeDevice.update({
        where: { userId_id: { userId: existing.userId, id: existing.id } },
        data: {
          role: data.role,
          signKey: Uint8Array.from(data.signKey),
          sealKey: Uint8Array.from(data.sealKey),
          consent: data.consent ? Uint8Array.from(data.consent) : null,
          status: data.status,
          sessionId: data.sessionId,
          lastUsedAt: data.lastUsedAt,
        },
      });
    }
    return tx.e2eeDevice.create({
      data: {
        id: data.id,
        userId: data.userId,
        role: data.role,
        signKey: Uint8Array.from(data.signKey),
        sealKey: Uint8Array.from(data.sealKey),
        consent: data.consent ? Uint8Array.from(data.consent) : null,
        status: data.status,
        sessionId: data.sessionId,
        lastUsedAt: data.lastUsedAt,
      },
    });
  }

  /**
   * Bring the person's device rows up to what these entries say: added ones,
   * or a whole list. Never names a session: only registering does.
   * @param options.replacing - A whole list of a higher generation: rows of
   *   the list before are replaced
   */
  private async applyEntries(
    tx: Prisma.TransactionClient,
    userId: string,
    entries: readonly e2ee.ListEntry[],
    options: { replacing?: boolean } = {},
  ): Promise<DeviceTransitions> {
    const existing = await tx.e2eeDevice.findMany({ where: { userId } });
    const before = new Map<string, DeviceRow>(
      existing.map((row) => [row.id, row]),
    );
    const after = new Map<string, DeviceState>();
    const removedSessionIds: string[] = [];
    const sessionUnknown: string[] = [];

    for (const entry of entries) {
      const parsed = parseEntry(entry.bytes);
      const sign = checkSignKeyBytes(parsed.subjectSign, 'sign key');
      const seal = checkSealKeyBytes(parsed.subjectSeal, 'seal key');
      const id = e2ee.bytesToUuid(await e2ee.deviceId(sign));
      if (id === null) throw new Error('device id is not 16 bytes');
      const old = before.get(id);
      const role = parsed.role === 2 ? 2 : 1;
      const removed = parsed.kind === 3;
      after.set(id, {
        role,
        signKey: Uint8Array.from(sign),
        sealKey: Uint8Array.from(seal),
        // A removal keeps the row's consent; an add brings its own
        consent: removed
          ? (after.get(id)?.consent ?? old?.consent ?? null)
          : parsed.consent,
        status: removed ? E2eeDeviceStatus.REMOVED : E2eeDeviceStatus.LISTED,
      });
      if (removed && role === 1) {
        if (old?.sessionId) removedSessionIds.push(old.sessionId);
        else if (old?.status !== E2eeDeviceStatus.REMOVED) {
          sessionUnknown.push(id);
        }
      }
    }

    const created: Prisma.E2eeDeviceCreateManyInput[] = [];
    const addedDeviceIds: string[] = [];
    for (const [id, state] of after) {
      const old = before.get(id);
      const data = {
        ...state,
        consent: state.consent ? Uint8Array.from(state.consent) : null,
      };
      if (old) {
        await tx.e2eeDevice.update({
          where: { userId_id: { userId, id } },
          data,
        });
      } else {
        created.push({ id, userId, ...data });
      }
      if (
        state.status === E2eeDeviceStatus.LISTED &&
        old?.status !== E2eeDeviceStatus.LISTED
      ) {
        addedDeviceIds.push(id);
      }
    }
    if (created.length > 0) {
      await tx.e2eeDevice.createMany({ data: created });
    }

    // A note names the add entry it was made for. A removed device, or a new
    // list, leaves it naming nothing, so it must not hold the place
    const removedIds = [...after]
      .filter(([, state]) => state.status === E2eeDeviceStatus.REMOVED)
      .map(([id]) => id);
    if (options.replacing || removedIds.length > 0) {
      await tx.e2eeHandover.deleteMany({
        where: options.replacing
          ? { userId }
          : { userId, deviceId: { in: removedIds } },
      });
    }

    // Rows the entries don't speak of
    const untouched = { userId, id: { notIn: [...after.keys()] } };
    if (options.replacing) {
      await tx.e2eeDevice.updateMany({
        where: {
          ...untouched,
          status: {
            in: [E2eeDeviceStatus.LISTED, E2eeDeviceStatus.REMOVED],
          },
        },
        data: { status: E2eeDeviceStatus.REPLACED, consent: null },
      });
    }
    // A consent was made for one list; a new one needs a new consent
    if (entries[0]?.number === 1) {
      await tx.e2eeDevice.updateMany({
        where: { ...untouched, status: E2eeDeviceStatus.WAITING },
        data: { consent: null },
      });
    }
    return { addedDeviceIds, removedSessionIds, sessionUnknown };
  }
}
