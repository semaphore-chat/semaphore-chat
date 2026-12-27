import {
  BadRequestException,
  ConflictException,
  Injectable,
  Logger,
  NotFoundException,
} from '@nestjs/common';
import { Cron, CronExpression } from '@nestjs/schedule';
import {
  e2ee,
  ServerEvents,
  type EeDevicePayload,
} from '@semaphore-chat/shared';
import { E2eeDeviceStatus, Prisma } from '@prisma/client';
import { DatabaseService } from '@/database/database.service';
import { InstanceService } from '@/instance/instance.service';
import { AuthService } from '@/auth/auth.service';
import { OidcApprovalService } from '@/oidc/oidc-approval.service';
import { proveItsYou } from '@/auth/prove-its-you';
import { WebsocketService } from '@/websocket/websocket.service';
import { RoomName } from '@/common/utils/room-name.util';
import { lockNewestE2eeList, lockUserForE2ee } from './e2ee-lock.util';
import {
  E2EE_GENERATION_AHEAD_SECONDS,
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
import { e2eeOffException, listConflictException } from './e2ee.errors';

const SUITE_DEVICE = 1;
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

interface DeviceTransitions {
  addedDeviceIds: string[];
  sessionsToRevoke: string[];
}

interface ListWriteOutcome {
  head: EeListHeadDto;
  changed: boolean;
  addedDeviceIds: string[];
  sessionsToRevoke: string[];
  revokeOtherSessions: boolean;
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

function deviceToDto(row: DeviceRow): EeDeviceDto {
  return {
    id: row.id,
    userId: row.userId,
    role: row.role,
    signKey: e2ee.bytesToBase64Url(row.signKey),
    sealKey: e2ee.bytesToBase64Url(row.sealKey),
    status: STATUS_VALUES[row.status],
    sessionId: row.sessionId,
    lastUsedAt: row.lastUsedAt ? row.lastUsedAt.toISOString() : null,
  };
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
  ) {}

  /** @throws ForbiddenException (E2EE_OFF) while an admin has it off */
  async assertOn(): Promise<void> {
    if (!(await this.instanceService.getSettings()).encryptedDms) {
      throw e2eeOffException();
    }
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
      sealed: false,
    };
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
    const role = dto.role ?? 1;
    const consentBytes =
      dto.consent === undefined
        ? null
        : decodeBase64Url(dto.consent, 'consent');
    const deviceIdBytes = await e2ee.deviceId(signKey);
    const deviceId = e2ee.bytesToUuid(deviceIdBytes);
    if (deviceId === null) throw new Error('device id is not 16 bytes');

    const outcome = await this.databaseService.$transaction(async (tx) => {
      if (!(await lockUserForE2ee(tx, userId))) {
        throw new NotFoundException('User not found');
      }
      const listRow = await lockNewestE2eeList(tx, userId);
      const stored = listRow
        ? await this.readStoredList(userIdBytes(userId), listRow.entries)
        : null;
      const existing = await tx.e2eeDevice.findUnique({
        where: { id: deviceId },
      });
      if (existing && existing.userId !== userId) {
        throw new ConflictException('This device is already registered');
      }

      const user = userIdBytes(userId);
      const now = new Date();

      if (stored === null) {
        const row = await this.upsertDevice(tx, existing, {
          id: deviceId,
          userId,
          role,
          signKey,
          sealKey,
          consent: null,
          status: E2eeDeviceStatus.WAITING,
          sessionId,
          lastUsedAt: now,
        });
        return { device: row, waiting: false };
      }

      const active = stored.active.find((entry) =>
        e2ee.equal(entry.sign, signKey),
      );
      if (active) {
        const activeRole = active.role === 'recovery' ? 2 : 1;
        if (activeRole !== role || !e2ee.equal(active.seal, sealKey)) {
          throw new ConflictException(
            'This device is on the list with other keys',
          );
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
        const row = await this.upsertDevice(tx, existing, {
          id: deviceId,
          userId,
          role,
          signKey,
          sealKey,
          consent:
            consentBytes !== null
              ? Uint8Array.from(consentBytes)
              : (existing?.consent ?? null),
          status: E2eeDeviceStatus.LISTED,
          sessionId,
          lastUsedAt: now,
        });
        return { device: row, waiting: false };
      }

      if (existing?.status === E2eeDeviceStatus.REPLACED) {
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
        const row = await this.upsertDevice(tx, existing, {
          id: deviceId,
          userId,
          role,
          signKey,
          sealKey,
          consent: existing.consent,
          status: E2eeDeviceStatus.REPLACED,
          sessionId,
          lastUsedAt: now,
        });
        return { device: row, waiting: false };
      }

      if (existing?.status === E2eeDeviceStatus.REMOVED) {
        if (consentBytes === null) {
          throw new BadRequestException('Consent is needed for this list');
        }
        await this.verifyConsent(
          user,
          stored.identity,
          role,
          signKey,
          sealKey,
          consentBytes,
        );
        const row = await this.upsertDevice(tx, existing, {
          id: deviceId,
          userId,
          role,
          signKey,
          sealKey,
          consent: Uint8Array.from(consentBytes),
          status: E2eeDeviceStatus.REMOVED,
          sessionId,
          lastUsedAt: now,
        });
        return { device: row, waiting: false };
      }

      if (consentBytes === null) {
        throw new BadRequestException('Consent is needed for this list');
      }
      await this.verifyConsent(
        user,
        stored.identity,
        role,
        signKey,
        sealKey,
        consentBytes,
      );
      const row = await this.upsertDevice(tx, existing, {
        id: deviceId,
        userId,
        role,
        signKey,
        sealKey,
        consent: Uint8Array.from(consentBytes),
        status: E2eeDeviceStatus.WAITING,
        sessionId,
        lastUsedAt: now,
      });
      const waiting =
        !existing ||
        existing.status !== E2eeDeviceStatus.WAITING ||
        existing.sessionId !== sessionId ||
        existing.consent === null;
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

    const current = await this.databaseService.e2eeDeviceList.findFirst({
      where: { userId },
      orderBy: { generation: 'desc' },
      select: { generation: true },
    });
    const needsProof =
      current !== null && candidate.generation > Number(current.generation);
    if (needsProof) {
      await this.proveListIdentity(userId, sessionId, dto);
    }

    const outcome = await this.databaseService.$transaction(async (tx) => {
      if (!(await lockUserForE2ee(tx, userId))) {
        throw new NotFoundException('User not found');
      }
      const listRow = await lockNewestE2eeList(tx, userId);
      const stored = listRow
        ? await this.readStoredList(user, listRow.entries)
        : null;

      if (stored === null) {
        await tx.e2eeDeviceList.create({
          data: {
            userId,
            generation: BigInt(candidate.generation),
            entries: Uint8Array.from(candidate.bytes),
            number: BigInt(candidate.head.number),
            head: Uint8Array.from(e2ee.headBytes(candidate.head)),
            identity: Uint8Array.from(candidate.identity),
          },
        });
        const transitions = await this.applyNewList(
          tx,
          userId,
          candidate,
          false,
          sessionId,
        );
        return {
          head: listHeadDto(userId, candidate),
          changed: true,
          addedDeviceIds: transitions.addedDeviceIds,
          sessionsToRevoke: transitions.sessionsToRevoke,
          revokeOtherSessions: false,
        };
      }

      const comparison = e2ee.compareLists(stored, candidate);
      switch (comparison.result) {
        case 'Same':
        case 'Shorter':
          return {
            head: listHeadDto(userId, stored),
            changed: false,
            addedDeviceIds: [],
            sessionsToRevoke: [],
            revokeOtherSessions: false,
          };
        case 'Longer': {
          const tail = candidate.entries
            .slice(stored.entries.length)
            .map((entry) => entry.bytes);
          const continued = await this.continueStored(stored, tail);
          if ('outcome' in continued) {
            throw this.refusalException(userId, stored, continued);
          }
          await tx.e2eeDeviceList.update({
            where: { id: listRow!.id },
            data: {
              entries: Uint8Array.from(continued.bytes),
              number: BigInt(continued.head.number),
              head: Uint8Array.from(e2ee.headBytes(continued.head)),
            },
          });
          const transitions = await this.applyNewEntries(tx, userId, tail);
          return {
            head: listHeadDto(userId, continued),
            changed: true,
            addedDeviceIds: transitions.addedDeviceIds,
            sessionsToRevoke: transitions.sessionsToRevoke,
            revokeOtherSessions: false,
          };
        }
        case 'StartedOver': {
          if (!needsProof) {
            throw new BadRequestException(
              'A new device list needs your password or a recent provider sign-in',
            );
          }
          await tx.e2eeDeviceList.create({
            data: {
              userId,
              generation: BigInt(candidate.generation),
              entries: Uint8Array.from(candidate.bytes),
              number: BigInt(candidate.head.number),
              head: Uint8Array.from(e2ee.headBytes(candidate.head)),
              identity: Uint8Array.from(candidate.identity),
            },
          });
          const transitions = await this.applyNewList(
            tx,
            userId,
            candidate,
            true,
            sessionId,
          );
          return {
            head: listHeadDto(userId, candidate),
            changed: true,
            addedDeviceIds: transitions.addedDeviceIds,
            sessionsToRevoke: transitions.sessionsToRevoke,
            revokeOtherSessions: true,
          };
        }
        case 'Fork':
        case 'Old':
          throw listConflictException(userId, stored.generation, stored.head);
        case 'DifferentUsers':
          throw new BadRequestException('Not this user');
      }
    });

    await this.afterListWrite(userId, sessionId, outcome);
    return outcome.head;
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
    const outcome = await this.databaseService.$transaction(async (tx) => {
      if (!(await lockUserForE2ee(tx, targetUserId))) {
        throw new NotFoundException('No device list for this user');
      }
      const listRow = await lockNewestE2eeList(tx, targetUserId);
      if (!listRow) {
        throw new NotFoundException('No device list for this user');
      }
      const stored = await this.readStoredList(user, listRow.entries);
      if (dto.generation !== stored.generation) {
        throw listConflictException(
          targetUserId,
          stored.generation,
          stored.head,
        );
      }

      const storedCount = stored.head.number;
      if (dto.from > storedCount + 1) {
        throw listConflictException(
          targetUserId,
          stored.generation,
          stored.head,
        );
      }

      let newEntries: Uint8Array[];
      if (dto.from <= storedCount) {
        const overlap = Math.min(decoded.length, storedCount - dto.from + 1);
        for (let i = 0; i < overlap; i++) {
          const expected = stored.entry(dto.from + i);
          if (!expected || !e2ee.equal(expected, decoded[i])) {
            throw listConflictException(
              targetUserId,
              stored.generation,
              stored.head,
            );
          }
        }
        if (decoded.length <= overlap) {
          return {
            head: listHeadDto(targetUserId, stored),
            changed: false,
            addedDeviceIds: [],
            sessionsToRevoke: [],
            revokeOtherSessions: false,
          };
        }
        newEntries = decoded.slice(overlap);
      } else {
        newEntries = decoded;
      }

      const continued = await this.continueStored(stored, newEntries);
      if ('outcome' in continued) {
        throw this.refusalException(targetUserId, stored, continued);
      }
      await tx.e2eeDeviceList.update({
        where: { id: listRow.id },
        data: {
          entries: Uint8Array.from(continued.bytes),
          number: BigInt(continued.head.number),
          head: Uint8Array.from(e2ee.headBytes(continued.head)),
        },
      });
      const transitions = await this.applyNewEntries(
        tx,
        targetUserId,
        newEntries,
      );
      return {
        head: listHeadDto(targetUserId, continued),
        changed: true,
        addedDeviceIds: transitions.addedDeviceIds,
        sessionsToRevoke: transitions.sessionsToRevoke,
        revokeOtherSessions: false,
      };
    });

    await this.afterListWrite(targetUserId, undefined, outcome);
    return outcome.head;
  }

  /**
   * Daily clean-up: a waiting device whose session is gone is dropped after a
   * day. A session is gone when it has no live refresh token (or none was
   * recorded).
   */
  @Cron(CronExpression.EVERY_DAY_AT_5AM)
  async cleanWaitingDevices(): Promise<number> {
    const cutoff = new Date(Date.now() - WAITING_DEVICE_AGE_MS);
    const candidates = await this.databaseService.e2eeDevice.findMany({
      where: {
        status: E2eeDeviceStatus.WAITING,
        OR: [{ lastUsedAt: null }, { lastUsedAt: { lt: cutoff } }],
      },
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
      .map((row) => row.id);
    if (drop.length === 0) return 0;
    await this.databaseService.e2eeDevice.deleteMany({
      where: { id: { in: drop }, status: E2eeDeviceStatus.WAITING },
    });
    this.logger.log(
      `Dropped ${drop.length} waiting device(s) whose session is gone`,
    );
    return drop.length;
  }

  private async afterListWrite(
    userId: string,
    sessionId: string | undefined,
    outcome: ListWriteOutcome,
  ): Promise<void> {
    if (!outcome.changed) return;
    for (const deviceId of outcome.addedDeviceIds) {
      this.emitDeviceEvent(userId, ServerEvents.E2EE_DEVICE_ADDED, deviceId);
    }
    for (const removedSessionId of outcome.sessionsToRevoke) {
      try {
        await this.authService.revokeSession(userId, removedSessionId);
      } catch (error) {
        this.logger.warn(
          `Could not end the session of a removed device of user ${userId}: ${error instanceof Error ? error.message : 'unknown error'}`,
        );
      }
    }
    await this.notifyListChanged(userId);
    if (outcome.revokeOtherSessions && sessionId) {
      try {
        const currentTokenId = await this.authService.findLiveTokenIdOfSession(
          userId,
          sessionId,
        );
        if (currentTokenId) {
          await this.authService.revokeAllOtherSessions(userId, currentTokenId);
        }
      } catch (error) {
        this.logger.warn(
          `Could not end the other sessions of user ${userId}: ${error instanceof Error ? error.message : 'unknown error'}`,
        );
      }
    }
    this.logger.log(
      `Device list of user ${userId} is at generation ${outcome.head.generation}, number ${outcome.head.number}`,
    );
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
    if (groups.length === 0) return;
    const others = await this.databaseService.directMessageGroupMember.findMany(
      {
        where: {
          groupId: { in: groups.map((group) => group.groupId) },
          userId: { not: userId },
        },
        select: { userId: true },
      },
    );
    const rooms = [
      ...new Set(others.map((member) => RoomName.user(member.userId))),
    ];
    if (rooms.length === 0) return;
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

  private async proveListIdentity(
    userId: string,
    sessionId: string,
    dto: CreateEeListDto,
  ): Promise<void> {
    if (dto.password === undefined && dto.oidcFlow === undefined) {
      throw new BadRequestException(
        'A new device list needs your password or a recent provider sign-in',
      );
    }
    if (dto.oidcFlow !== undefined && dto.proofNonce === undefined) {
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
        password: dto.password,
        oidcFlow: dto.oidcFlow,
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
        where: { id: existing.id },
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

  private async applyNewList(
    tx: Prisma.TransactionClient,
    userId: string,
    list: e2ee.DeviceList,
    replacing: boolean,
    sessionId?: string,
  ): Promise<DeviceTransitions> {
    const existing = await tx.e2eeDevice.findMany({ where: { userId } });
    const byId = new Map(existing.map((row) => [row.id, row]));
    const consentById = new Map<string, Uint8Array>();
    for (const entry of list.entries) {
      const parsed = parseEntry(entry.bytes);
      if (parsed.kind !== 2 || parsed.consent === null) continue;
      const checked = e2ee.checkSignKey(parsed.subjectSign);
      if (!checked.ok) continue;
      const id = e2ee.bytesToUuid(await e2ee.deviceId(checked.key));
      if (id) consentById.set(id, parsed.consent);
    }

    const activeIds = new Set<string>();
    const addedDeviceIds: string[] = [];
    const ownDeviceId =
      sessionId && list.active.length === 1 && list.active[0].role === 'app'
        ? e2ee.bytesToUuid(
            await e2ee.deviceId(
              checkSignKeyBytes(list.active[0].sign, 'sign key'),
            ),
          )
        : null;
    for (const active of list.active) {
      const signChecked = e2ee.checkSignKey(active.sign);
      const sealChecked = e2ee.checkSealKey(active.seal);
      if (!signChecked.ok || !sealChecked.ok) continue;
      const id = e2ee.bytesToUuid(await e2ee.deviceId(signChecked.key));
      if (!id) continue;
      activeIds.add(id);
      const role = active.role === 'recovery' ? 2 : 1;
      const consent = consentById.get(id) ?? null;
      const old = byId.get(id);
      const takesSession = id === ownDeviceId;
      if (old) {
        await tx.e2eeDevice.update({
          where: { id },
          data: {
            role,
            signKey: Uint8Array.from(signChecked.key),
            sealKey: Uint8Array.from(sealChecked.key),
            consent: consent ? Uint8Array.from(consent) : null,
            status: E2eeDeviceStatus.LISTED,
            ...(takesSession && !old.sessionId
              ? { sessionId, lastUsedAt: new Date() }
              : {}),
          },
        });
        if (old.status !== E2eeDeviceStatus.LISTED) {
          addedDeviceIds.push(id);
        }
      } else {
        await tx.e2eeDevice.create({
          data: {
            id,
            userId,
            role,
            signKey: Uint8Array.from(signChecked.key),
            sealKey: Uint8Array.from(sealChecked.key),
            consent: consent ? Uint8Array.from(consent) : null,
            status: E2eeDeviceStatus.LISTED,
            sessionId: takesSession ? sessionId : null,
            lastUsedAt: takesSession ? new Date() : null,
          },
        });
        addedDeviceIds.push(id);
      }
    }

    for (const old of existing) {
      if (activeIds.has(old.id)) continue;
      if (replacing) {
        if (
          old.status === E2eeDeviceStatus.LISTED ||
          old.status === E2eeDeviceStatus.REMOVED
        ) {
          await tx.e2eeDevice.update({
            where: { id: old.id },
            data: {
              status: E2eeDeviceStatus.REPLACED,
              consent: null,
            },
          });
        } else if (old.status === E2eeDeviceStatus.WAITING) {
          await tx.e2eeDevice.update({
            where: { id: old.id },
            data: { consent: null },
          });
        }
      } else if (old.status === E2eeDeviceStatus.WAITING) {
        await tx.e2eeDevice.update({
          where: { id: old.id },
          data: { consent: null },
        });
      }
    }
    return { addedDeviceIds, sessionsToRevoke: [] };
  }

  private async applyNewEntries(
    tx: Prisma.TransactionClient,
    userId: string,
    entries: Uint8Array[],
  ): Promise<DeviceTransitions> {
    const existing = await tx.e2eeDevice.findMany({ where: { userId } });
    const byId = new Map<string, DeviceRow>(
      existing.map((row) => [row.id, row]),
    );
    const addedDeviceIds: string[] = [];
    const sessionsToRevoke: string[] = [];

    for (const raw of entries) {
      const parsed = parseEntry(raw);
      const signChecked = e2ee.checkSignKey(parsed.subjectSign);
      const sealChecked = e2ee.checkSealKey(parsed.subjectSeal);
      if (!signChecked.ok || !sealChecked.ok) continue;
      const id = e2ee.bytesToUuid(await e2ee.deviceId(signChecked.key));
      if (!id) continue;
      const role = parsed.role === 2 ? 2 : 1;
      const old = byId.get(id);
      const signKey = Uint8Array.from(signChecked.key);
      const sealKey = Uint8Array.from(sealChecked.key);

      if (parsed.kind === 2) {
        const consent = parsed.consent ? Uint8Array.from(parsed.consent) : null;
        if (old) {
          const updated = await tx.e2eeDevice.update({
            where: { id },
            data: {
              role,
              signKey,
              sealKey,
              consent,
              status: E2eeDeviceStatus.LISTED,
            },
          });
          byId.set(id, updated);
        } else {
          const created = await tx.e2eeDevice.create({
            data: {
              id,
              userId,
              role,
              signKey,
              sealKey,
              consent,
              status: E2eeDeviceStatus.LISTED,
              sessionId: null,
              lastUsedAt: null,
            },
          });
          byId.set(id, created);
        }
        addedDeviceIds.push(id);
      } else if (parsed.kind === 3) {
        if (old) {
          if (old.sessionId && role === 1) {
            sessionsToRevoke.push(old.sessionId);
          }
          const updated = await tx.e2eeDevice.update({
            where: { id },
            data: {
              role,
              signKey,
              sealKey,
              status: E2eeDeviceStatus.REMOVED,
            },
          });
          byId.set(id, updated);
        } else {
          const created = await tx.e2eeDevice.create({
            data: {
              id,
              userId,
              role,
              signKey,
              sealKey,
              consent: null,
              status: E2eeDeviceStatus.REMOVED,
              sessionId: null,
              lastUsedAt: null,
            },
          });
          byId.set(id, created);
        }
      } else if (parsed.kind === 4) {
        if (old) {
          const updated = await tx.e2eeDevice.update({
            where: { id },
            data: {
              role,
              signKey,
              sealKey,
              consent: null,
              status: E2eeDeviceStatus.LISTED,
            },
          });
          byId.set(id, updated);
        } else {
          const created = await tx.e2eeDevice.create({
            data: {
              id,
              userId,
              role,
              signKey,
              sealKey,
              consent: null,
              status: E2eeDeviceStatus.LISTED,
              sessionId: null,
              lastUsedAt: null,
            },
          });
          byId.set(id, created);
        }
      }
    }
    return { addedDeviceIds, sessionsToRevoke };
  }
}
