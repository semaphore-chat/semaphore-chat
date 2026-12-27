import {
  BadRequestException,
  ConflictException,
  ForbiddenException,
  Injectable,
  Logger,
  NotFoundException,
} from '@nestjs/common';
import { Cron, CronExpression } from '@nestjs/schedule';
import { e2ee } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import {
  lockDirectMessageForE2ee,
  lockE2eeUsersAndLists,
  type LockedE2eeListRow,
} from './e2ee-lock.util';
import { newestRecord } from './e2ee-dm.util';
import { E2EE_MAX_MISSING_KEYS, E2EE_SEALED_KEY_BYTES } from './e2ee.constants';
import {
  EeHandoverDto,
  EeKeyDto,
  EeKeyHeaderDto,
  EeKeySealResultDto,
  EeKeyStoredDto,
  GetEeMissingKeysQueryDto,
  PostEeKeyDto,
  PostEeKeySealsDto,
  PutEeHandoverDto,
} from './e2ee-keys.dto';
import { keyStaleException } from './e2ee.errors';
import { E2eeService } from './e2ee.service';

const CLEANUP_BATCH = 100;

interface DecodedSeal {
  user: string;
  device: string;
  sealed: Uint8Array;
  key: string;
}

interface ActiveEntry {
  deviceId: string;
  role: 'app' | 'recovery';
  sign: e2ee.SignKey;
}

interface HeadNow {
  userId: string;
  head: e2ee.Head;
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

function canonicalUuid(value: string, field: string): string {
  const bytes = e2ee.uuidToBytes(value);
  const canonical = bytes === null ? null : e2ee.bytesToUuid(bytes);
  if (canonical === null) throw new BadRequestException(`Not a ${field}`);
  return canonical;
}

function uuidBytes(value: string, field: string): Uint8Array {
  const bytes = e2ee.uuidToBytes(value);
  if (bytes === null) throw new BadRequestException(`Not a ${field}`);
  return bytes;
}

function decodeKeyRef(value: string): e2ee.Hash {
  const bytes = decodeBase64Url(value, 'keyRef');
  const hash = e2ee.hashFromBytes(bytes);
  if (hash === null) {
    throw new BadRequestException('keyRef is not 32 bytes');
  }
  return hash;
}

function decodeSealed(value: string, field: string): Uint8Array {
  const bytes = decodeBase64Url(value, field);
  if (bytes.length !== E2EE_SEALED_KEY_BYTES) {
    throw new BadRequestException(`${field} is not 81 bytes`);
  }
  return bytes;
}

function handoverToDto(row: {
  deviceId: string;
  note: Uint8Array;
  createdAt: Date;
}): EeHandoverDto {
  return {
    deviceId: row.deviceId,
    note: e2ee.bytesToBase64Url(row.note),
    createdAt: row.createdAt.toISOString(),
  };
}

@Injectable()
export class E2eeKeysService {
  private readonly logger = new Logger(E2eeKeysService.name);

  constructor(
    private readonly databaseService: DatabaseService,
    private readonly e2eeService: E2eeService,
  ) {}

  /**
   * Store a sending key's header and one seal for every active entry of both
   * people's newest lists, under the DM, User and list locks.
   */
  async postKeys(
    callerId: string,
    sessionId: string,
    dto: PostEeKeyDto,
  ): Promise<EeKeyStoredDto> {
    const dmId = canonicalUuid(dto.dm, 'dm');
    const deviceId = canonicalUuid(dto.device, 'device');
    const headerBytes = decodeBase64Url(dto.header, 'header');
    const keyRef = await e2ee.keyRef(headerBytes);
    const callerBytes = userIdBytes(callerId);
    const seals = this.decodeSeals(dto.seals, 'seals');

    return this.databaseService.$transaction(async (tx) => {
      if (!(await lockDirectMessageForE2ee(tx, dmId))) {
        throw new NotFoundException('Direct message not found');
      }
      const group = await tx.directMessageGroup.findUnique({
        where: { id: dmId },
        select: { isGroup: true },
      });
      const members = await tx.directMessageGroupMember.findMany({
        where: { groupId: dmId },
        select: { userId: true },
      });
      if (!group) throw new NotFoundException('Direct message not found');
      const memberIds = [
        ...new Set(members.map((member) => member.userId)),
      ].sort();
      if (!memberIds.includes(callerId)) {
        throw new NotFoundException('Direct message not found');
      }
      if (group.isGroup || memberIds.length !== 2) {
        throw new BadRequestException(
          'Encrypted keys need a two-person direct message',
        );
      }
      const lists = await lockE2eeUsersAndLists(tx, memberIds);
      if (lists === null) {
        throw new BadRequestException('Both people need an account');
      }
      const otherId = memberIds.find((id) => id !== callerId);
      if (otherId === undefined) {
        throw new BadRequestException(
          'Encrypted keys need a two-person direct message',
        );
      }
      const callerRow = lists.get(callerId);
      const otherRow = lists.get(otherId);
      if (!callerRow || !otherRow) {
        throw new BadRequestException('Both people need a device list');
      }
      const callerList = await this.readLockedList(callerRow);
      const otherList = await this.readLockedList(otherRow);
      const listsByUser = new Map<string, e2ee.DeviceList>([
        [callerId, callerList],
        [otherId, otherList],
      ]);
      const headsNow: HeadNow[] = memberIds.map((userId) => ({
        userId,
        head: listsByUser.get(userId)!.head,
      }));

      const deviceRow = await tx.e2eeDevice.findUnique({
        where: { userId_id: { userId: callerId, id: deviceId } },
      });
      if (!deviceRow || deviceRow.sessionId !== sessionId) {
        throw new BadRequestException(
          'The session does not stand on this device',
        );
      }
      const callerEntry = (await this.activeEntries(callerList)).find(
        (entry) => entry.deviceId === deviceId,
      );
      if (!callerEntry || callerEntry.role !== 'app') {
        throw new BadRequestException(
          'The device is not an active app on the caller list',
        );
      }

      const existing = await tx.e2eeSendingKey.findUnique({
        where: { keyRef: Uint8Array.from(keyRef) },
        include: { seals: true },
      });
      if (existing) {
        if (
          existing.directMessageGroupId === dmId &&
          existing.userId === callerId &&
          existing.deviceId === deviceId &&
          e2ee.equal(existing.header, headerBytes) &&
          this.sameSeals(existing.seals, seals)
        ) {
          return this.storedDto(keyRef, headerBytes);
        }
        throw new ConflictException('This key ref is already stored');
      }

      const record = await newestRecord(tx, dmId);
      const people: [e2ee.UserId, e2ee.UserId] = [
        userIdBytes(memberIds[0]),
        userIdBytes(memberIds[1]),
      ];
      const currentLists = [callerList, otherList];
      const read = await e2ee.readHeader(headerBytes, {
        keyRef,
        chat: uuidBytes(dmId, 'dm') as e2ee.ChatId,
        people,
        me: callerBytes,
        lists: currentLists,
      });
      if ('outcome' in read) {
        if (read.outcome === 'waiting' && read.step === 5) {
          throw keyStaleException(headsNow, record?.number ?? 0);
        }
        this.logger.warn(
          `Sending key header refused: ${read.outcome} at step ${read.step}: ${read.reason}`,
        );
        throw new BadRequestException(
          read.outcome === 'tooNew'
            ? 'This header uses a newer version of the format'
            : `This header is damaged: ${read.reason}`,
        );
      }
      const header = read;
      if (
        !e2ee.equal(header.user, callerBytes) ||
        !e2ee.equal(header.device, uuidBytes(deviceId, 'device'))
      ) {
        throw new BadRequestException('The header is for another device');
      }
      const headsMatch =
        header.members.length === 2 &&
        header.members.every((member) => {
          const userId = e2ee.bytesToUuid(member.user);
          const list = userId === null ? undefined : listsByUser.get(userId);
          return (
            list !== undefined &&
            e2ee.equal(e2ee.headBytes(member.head), e2ee.headBytes(list.head))
          );
        });
      if (!headsMatch) {
        throw keyStaleException(headsNow, record?.number ?? 0);
      }
      if (
        record === null ||
        header.record.number !== record.number ||
        !e2ee.equal(header.record.hash, record.hash)
      ) {
        throw keyStaleException(headsNow, record?.number ?? 0);
      }

      const expected = new Set<string>();
      for (const [userId, list] of listsByUser) {
        for (const entry of await this.activeEntries(list)) {
          expected.add(`${userId}:${entry.deviceId}`);
        }
      }
      const seen = new Set<string>();
      for (const seal of seals) {
        if (!expected.has(seal.key)) {
          throw new BadRequestException(
            'A seal is for a device that is not active',
          );
        }
        if (seen.has(seal.key)) {
          throw new BadRequestException('A seal is listed twice');
        }
        seen.add(seal.key);
      }
      if (seen.size !== expected.size) {
        throw new BadRequestException('A seal is missing for an active device');
      }

      await tx.e2eeSendingKey.create({
        data: {
          keyRef: Uint8Array.from(keyRef),
          directMessageGroupId: dmId,
          userId: callerId,
          deviceId,
          header: Uint8Array.from(headerBytes),
          recordNumber: BigInt(record.number),
        },
      });
      await tx.e2eeSealedKey.createMany({
        data: seals.map((seal) => ({
          keyRef: Uint8Array.from(keyRef),
          userId: seal.user,
          deviceId: seal.device,
          sealed: Uint8Array.from(seal.sealed),
        })),
      });
      return this.storedDto(keyRef, headerBytes);
    });
  }

  /**
   * Read headers and the caller's own seals for the key refs, only for DMs
   * the caller is a member of. Unknown or forbidden refs are left out.
   */
  async getKeys(callerId: string, refs: string[]): Promise<EeKeyDto[]> {
    const wanted = new Map<string, e2ee.Hash>();
    for (const ref of refs) {
      if (!wanted.has(ref)) wanted.set(ref, decodeKeyRef(ref));
    }
    if (wanted.size === 0) return [];
    const keys = await this.databaseService.e2eeSendingKey.findMany({
      where: {
        keyRef: {
          in: [...wanted.values()].map((hash) => Uint8Array.from(hash)),
        },
      },
    });
    if (keys.length === 0) return [];
    const dmIds = [...new Set(keys.map((key) => key.directMessageGroupId))];
    const memberships =
      await this.databaseService.directMessageGroupMember.findMany({
        where: { userId: callerId, groupId: { in: dmIds } },
        select: { groupId: true },
      });
    const allowedDms = new Set(memberships.map((row) => row.groupId));
    const allowed = keys.filter((key) =>
      allowedDms.has(key.directMessageGroupId),
    );
    if (allowed.length === 0) return [];
    const byRef = new Map(
      allowed.map((key) => [e2ee.bytesToBase64Url(key.keyRef), key]),
    );
    const seals = await this.databaseService.e2eeSealedKey.findMany({
      where: {
        keyRef: { in: allowed.map((key) => Uint8Array.from(key.keyRef)) },
        userId: callerId,
      },
      orderBy: { deviceId: 'asc' },
    });
    const sealsByRef = new Map<
      string,
      Array<{ device: string; sealed: string }>
    >();
    for (const seal of seals) {
      const ref = e2ee.bytesToBase64Url(seal.keyRef);
      const list = sealsByRef.get(ref) ?? [];
      list.push({
        device: seal.deviceId,
        sealed: e2ee.bytesToBase64Url(seal.sealed),
      });
      sealsByRef.set(ref, list);
    }
    const answer: EeKeyDto[] = [];
    for (const ref of wanted.keys()) {
      const key = byRef.get(ref);
      if (!key) continue;
      answer.push({
        ref,
        header: e2ee.bytesToBase64Url(key.header),
        seals: sealsByRef.get(ref) ?? [],
      });
    }
    return answer;
  }

  /**
   * Newest first, keys that have a seal for at least one of the caller's
   * active devices but none for `device`.
   */
  async getMissingKeys(
    callerId: string,
    query: GetEeMissingKeysQueryDto,
  ): Promise<EeKeyHeaderDto[]> {
    const targetId = canonicalUuid(query.device, 'device');
    const newest = await this.databaseService.e2eeDeviceList.findFirst({
      where: { userId: callerId },
      orderBy: { generation: 'desc' },
    });
    if (!newest) throw new BadRequestException('No device list');
    const list = await this.readStoredList(callerId, newest.entries);
    const active = await this.activeEntries(list);
    if (!active.some((entry) => entry.deviceId === targetId)) {
      throw new BadRequestException(
        'The device is not active on the caller list',
      );
    }
    const activeIds = [...new Set(active.map((entry) => entry.deviceId))];
    const memberships =
      await this.databaseService.directMessageGroupMember.findMany({
        where: { userId: callerId },
        select: { groupId: true },
      });
    if (memberships.length === 0) return [];

    const baseWhere = {
      directMessageGroupId: {
        in: [...new Set(memberships.map((row) => row.groupId))],
      },
      AND: [
        {
          seals: {
            some: { userId: callerId, deviceId: { in: activeIds } },
          },
        },
        { seals: { none: { userId: callerId, deviceId: targetId } } },
      ],
    };
    const limit = query.limit ?? E2EE_MAX_MISSING_KEYS;
    const select = { keyRef: true, header: true } as const;
    let rows: Array<{ keyRef: Uint8Array; header: Uint8Array }>;
    if (query.before === undefined) {
      rows = await this.databaseService.e2eeSendingKey.findMany({
        where: baseWhere,
        orderBy: [{ createdAt: 'desc' }, { keyRef: 'asc' }],
        take: limit,
        select,
      });
    } else {
      const cursorRef = decodeKeyRef(query.before);
      const cursor = await this.databaseService.e2eeSendingKey.findUnique({
        where: { keyRef: Uint8Array.from(cursorRef) },
        select: { createdAt: true, keyRef: true },
      });
      if (!cursor) {
        throw new BadRequestException('Unknown key ref for before');
      }
      const equal = await this.databaseService.e2eeSendingKey.findMany({
        where: { ...baseWhere, createdAt: cursor.createdAt },
        orderBy: { keyRef: 'asc' },
        select,
      });
      const afterEqual = equal
        .filter((row) => e2ee.compareBytes(row.keyRef, cursor.keyRef) > 0)
        .slice(0, limit);
      const older =
        afterEqual.length >= limit
          ? []
          : await this.databaseService.e2eeSendingKey.findMany({
              where: { ...baseWhere, createdAt: { lt: cursor.createdAt } },
              orderBy: [{ createdAt: 'desc' }, { keyRef: 'asc' }],
              take: limit - afterEqual.length,
              select,
            });
      rows = [...afterEqual, ...older];
    }
    return rows.map((row) => ({
      ref: e2ee.bytesToBase64Url(row.keyRef),
      header: e2ee.bytesToBase64Url(row.header),
    }));
  }

  /**
   * Store seals for another own device. A seal that is there is never
   * overwritten; each answer says stored, present or unknown.
   */
  async postSeals(
    callerId: string,
    sessionId: string,
    dto: PostEeKeySealsDto,
  ): Promise<EeKeySealResultDto[]> {
    const targetId = canonicalUuid(dto.device, 'device');
    const seals = dto.seals.map((item, index) => ({
      ref: item.keyRef,
      keyRef: decodeKeyRef(item.keyRef),
      sealed: decodeSealed(item.sealed, `seals[${index}].sealed`),
    }));
    if (new Set(seals.map((item) => item.ref)).size !== seals.length) {
      throw new BadRequestException('A key ref is listed twice');
    }

    return this.databaseService.$transaction(async (tx) => {
      const lists = await lockE2eeUsersAndLists(tx, [callerId]);
      if (lists === null) throw new NotFoundException('User not found');
      const listRow = lists.get(callerId);
      if (!listRow) throw new BadRequestException('No device list');
      const list = await this.readLockedList(listRow);
      const active = await this.activeEntries(list);
      if (!active.some((entry) => entry.deviceId === targetId)) {
        throw new BadRequestException(
          'The target device is not active on the caller list',
        );
      }
      const sessionRow = await tx.e2eeDevice.findFirst({
        where: { userId: callerId, sessionId },
        orderBy: { createdAt: 'desc' },
      });
      const sessionDevice =
        sessionRow === null
          ? undefined
          : active.find(
              (entry) =>
                entry.role === 'app' &&
                entry.deviceId === sessionRow.id &&
                e2ee.equal(entry.sign, sessionRow.signKey),
            );
      if (!sessionRow || !sessionDevice) {
        throw new BadRequestException(
          'The session device is not an active app on the caller list',
        );
      }

      const keys = await tx.e2eeSendingKey.findMany({
        where: {
          keyRef: {
            in: seals.map((item) => Uint8Array.from(item.keyRef)),
          },
        },
        select: { keyRef: true, directMessageGroupId: true },
      });
      const keyByRef = new Map(
        keys.map((key) => [e2ee.bytesToBase64Url(key.keyRef), key]),
      );
      const dmIds = [...new Set(keys.map((key) => key.directMessageGroupId))];
      const memberships = dmIds.length
        ? await tx.directMessageGroupMember.findMany({
            where: { userId: callerId, groupId: { in: dmIds } },
            select: { groupId: true },
          })
        : [];
      const allowedDms = new Set(memberships.map((row) => row.groupId));
      const knownRefs = seals.filter((item) => {
        const key = keyByRef.get(item.ref);
        return key !== undefined && allowedDms.has(key.directMessageGroupId);
      });
      const existing = knownRefs.length
        ? await tx.e2eeSealedKey.findMany({
            where: {
              keyRef: {
                in: knownRefs.map((item) => Uint8Array.from(item.keyRef)),
              },
              userId: callerId,
              deviceId: targetId,
            },
            select: { keyRef: true },
          })
        : [];
      const presentRefs = new Set(
        existing.map((row) => e2ee.bytesToBase64Url(row.keyRef)),
      );
      const toInsert = knownRefs.filter((item) => !presentRefs.has(item.ref));
      if (toInsert.length > 0) {
        await tx.e2eeSealedKey.createMany({
          data: toInsert.map((item) => ({
            keyRef: Uint8Array.from(item.keyRef),
            userId: callerId,
            deviceId: targetId,
            sealed: Uint8Array.from(item.sealed),
          })),
          skipDuplicates: true,
        });
      }
      return seals.map((item) => {
        const key = keyByRef.get(item.ref);
        if (!key || !allowedDms.has(key.directMessageGroupId)) {
          return { ref: item.ref, status: 'unknown' as const };
        }
        if (presentRefs.has(item.ref)) {
          return { ref: item.ref, status: 'present' as const };
        }
        return { ref: item.ref, status: 'stored' as const };
      });
    });
  }

  /** Delete the seal of the caller's own current session device. */
  async deleteSeal(
    callerId: string,
    sessionId: string,
    keyRefText: string,
    deviceText?: string,
  ): Promise<void> {
    const keyRef = decodeKeyRef(keyRefText);
    const queryDevice =
      deviceText === undefined
        ? undefined
        : canonicalUuid(deviceText, 'device');
    await this.databaseService.$transaction(async (tx) => {
      const lists = await lockE2eeUsersAndLists(tx, [callerId]);
      if (lists === null) throw new NotFoundException('User not found');
      const sessionRow = await tx.e2eeDevice.findFirst({
        where: { userId: callerId, sessionId },
        orderBy: { createdAt: 'desc' },
      });
      if (!sessionRow) {
        throw new BadRequestException('No current session device');
      }
      if (queryDevice !== undefined && queryDevice !== sessionRow.id) {
        throw new ForbiddenException(
          'Only the current session device may delete its seal',
        );
      }
      await tx.e2eeSealedKey.deleteMany({
        where: {
          keyRef: Uint8Array.from(keyRef),
          userId: callerId,
          deviceId: sessionRow.id,
        },
      });
    });
  }

  /** Store the handover note for another own device, once. */
  async putHandover(
    callerId: string,
    sessionId: string,
    deviceIdText: string,
    dto: PutEeHandoverDto,
  ): Promise<EeHandoverDto> {
    const receiverId = canonicalUuid(deviceIdText, 'device');
    const receiverBytes = uuidBytes(receiverId, 'device') as e2ee.DeviceId;
    const noteBytes = decodeBase64Url(dto.note, 'note');
    const callerBytes = userIdBytes(callerId);

    return this.databaseService.$transaction(async (tx) => {
      const lists = await lockE2eeUsersAndLists(tx, [callerId]);
      if (lists === null) throw new NotFoundException('User not found');
      const listRow = lists.get(callerId);
      if (!listRow) throw new BadRequestException('No device list');
      const list = await this.readLockedList(listRow);
      const active = await this.activeEntries(list);
      const sessionRow = await tx.e2eeDevice.findFirst({
        where: { userId: callerId, sessionId },
        orderBy: { createdAt: 'desc' },
      });
      const sessionDevice =
        sessionRow === null
          ? undefined
          : active.find(
              (entry) =>
                entry.role === 'app' &&
                entry.deviceId === sessionRow.id &&
                e2ee.equal(entry.sign, sessionRow.signKey),
            );
      if (!sessionRow || !sessionDevice) {
        throw new BadRequestException(
          'The session device is not an active app on the caller list',
        );
      }
      const added = await e2ee.findNoteAddEntry(list, receiverBytes);
      if (added === null || added.role !== 'app') {
        throw new BadRequestException('No add entry for this device');
      }
      if (!e2ee.equal(added.signer, sessionRow.signKey)) {
        throw new BadRequestException('Another device added this device');
      }
      const outer = await e2ee.readNoteOuter(noteBytes, {
        list,
        user: callerBytes,
        own: added.sign,
        ownSeal: added.seal,
      });
      if ('outcome' in outer) {
        this.logger.warn(
          `Handover note refused: ${outer.outcome} at step ${outer.step}: ${outer.reason}`,
        );
        throw new BadRequestException('The handover note does not fit');
      }
      if (
        !e2ee.equal(outer.user, callerBytes) ||
        !e2ee.equal(outer.receiver, receiverBytes)
      ) {
        throw new BadRequestException(
          'The handover note is for another device',
        );
      }
      const existing = await tx.e2eeHandover.findUnique({
        where: {
          userId_deviceId: { userId: callerId, deviceId: receiverId },
        },
      });
      if (existing) {
        if (e2ee.equal(existing.note, noteBytes)) {
          return handoverToDto(existing);
        }
        throw new ConflictException(
          'A handover note is already stored for this device',
        );
      }
      const created = await tx.e2eeHandover.create({
        data: {
          userId: callerId,
          deviceId: receiverId,
          note: Uint8Array.from(noteBytes),
        },
      });
      return handoverToDto(created);
    });
  }

  /** Read the handover note of the caller's own current session device. */
  async getHandover(
    callerId: string,
    sessionId: string,
    deviceIdText: string,
  ): Promise<EeHandoverDto> {
    const deviceId = canonicalUuid(deviceIdText, 'device');
    const sessionRow = await this.databaseService.e2eeDevice.findFirst({
      where: { userId: callerId, sessionId },
      orderBy: { createdAt: 'desc' },
    });
    if (!sessionRow || sessionRow.id !== deviceId) {
      throw new ForbiddenException(
        'Only the current session device may read its handover note',
      );
    }
    const row = await this.databaseService.e2eeHandover.findUnique({
      where: { userId_deviceId: { userId: callerId, deviceId } },
    });
    if (!row) throw new NotFoundException('No handover note for this device');
    return handoverToDto(row);
  }

  /**
   * Daily clean-up: drops waiting devices whose session is gone, seals of
   * entries removed on the newest list (never of a list started over), and
   * handover notes of removed devices. Unused keys are kept.
   */
  @Cron(CronExpression.EVERY_DAY_AT_5AM)
  async cleanupE2ee(): Promise<void> {
    const waiting = await this.e2eeService.cleanWaitingDevices();
    const removed = await this.cleanRemovedDevices();
    this.logger.log(
      `Cleaned up ${waiting} waiting device(s), ${removed.seals} removed seal(s) and ${removed.notes} handover note(s)`,
    );
  }

  private async cleanRemovedDevices(): Promise<{
    seals: number;
    notes: number;
  }> {
    let seals = 0;
    let notes = 0;
    let damaged = 0;
    let cursor: string | undefined;
    for (;;) {
      const users = await this.databaseService.e2eeDeviceList.findMany({
        where: cursor === undefined ? undefined : { userId: { gt: cursor } },
        distinct: ['userId'],
        select: { userId: true },
        orderBy: { userId: 'asc' },
        take: CLEANUP_BATCH,
      });
      if (users.length === 0) break;
      const userIds = users.map((row) => row.userId);
      const rows = await this.databaseService.e2eeDeviceList.findMany({
        where: { userId: { in: userIds } },
        orderBy: [{ userId: 'asc' }, { generation: 'desc' }],
        select: { userId: true, generation: true, entries: true },
      });
      const newest = new Map<string, Uint8Array>();
      for (const row of rows) {
        if (!newest.has(row.userId)) newest.set(row.userId, row.entries);
      }
      for (const [userId, entries] of newest) {
        const read = await e2ee.readList(userIdBytes(userId), entries);
        if ('outcome' in read) {
          damaged++;
          continue;
        }
        const removed = await this.removedDeviceIds(read);
        if (removed.length === 0) continue;
        const [sealResult, noteResult] = await Promise.all([
          this.databaseService.e2eeSealedKey.deleteMany({
            where: { userId, deviceId: { in: removed } },
          }),
          this.databaseService.e2eeHandover.deleteMany({
            where: { userId, deviceId: { in: removed } },
          }),
        ]);
        seals += sealResult.count;
        notes += noteResult.count;
      }
      cursor = userIds[userIds.length - 1];
      if (users.length < CLEANUP_BATCH) break;
    }
    if (damaged > 0) {
      this.logger.warn(`Skipped ${damaged} damaged device list(s)`);
    }
    return { seals, notes };
  }

  private decodeSeals(
    items: Array<{ user: string; device: string; sealed: string }>,
    field: string,
  ): DecodedSeal[] {
    return items.map((item, index) => {
      const user = canonicalUuid(item.user, `${field}[${index}].user`);
      const device = canonicalUuid(item.device, `${field}[${index}].device`);
      const sealed = decodeSealed(item.sealed, `${field}[${index}].sealed`);
      return { user, device, sealed, key: `${user}:${device}` };
    });
  }

  private sameSeals(
    stored: Array<{ userId: string; deviceId: string; sealed: Uint8Array }>,
    incoming: DecodedSeal[],
  ): boolean {
    if (stored.length !== incoming.length) return false;
    const byKey = new Map(incoming.map((seal) => [seal.key, seal.sealed]));
    for (const row of stored) {
      const bytes = byKey.get(`${row.userId}:${row.deviceId}`);
      if (bytes === undefined || !e2ee.equal(row.sealed, bytes)) return false;
    }
    return true;
  }

  private storedDto(keyRef: e2ee.Hash, header: Uint8Array): EeKeyStoredDto {
    return {
      ref: e2ee.bytesToBase64Url(keyRef),
      header: e2ee.bytesToBase64Url(header),
    };
  }

  private async readStoredList(
    userId: string,
    bytes: Uint8Array,
  ): Promise<e2ee.DeviceList> {
    const read = await e2ee.readList(userIdBytes(userId), bytes);
    if ('outcome' in read) {
      this.logger.error(
        `Stored device list is damaged: ${read.outcome} at step ${read.step}: ${read.reason}`,
      );
      throw new Error('Stored device list is damaged');
    }
    return read;
  }

  private async readLockedList(
    row: LockedE2eeListRow,
  ): Promise<e2ee.DeviceList> {
    return this.readStoredList(row.userId, row.entries);
  }

  private async activeEntries(list: e2ee.DeviceList): Promise<ActiveEntry[]> {
    const out: ActiveEntry[] = [];
    for (const active of list.active) {
      const id = e2ee.bytesToUuid(await e2ee.deviceId(active.sign));
      if (id === null) throw new Error('device id is not 16 bytes');
      out.push({ deviceId: id, role: active.role, sign: active.sign });
    }
    return out;
  }

  private async removedDeviceIds(list: e2ee.DeviceList): Promise<string[]> {
    const out: string[] = [];
    for (const entry of list.entries) {
      const raw = entry.bytes;
      if (raw[3] !== 3) continue;
      const sign = e2ee.checkSignKey(raw.subarray(46, 78));
      if (!sign.ok) continue;
      const id = e2ee.bytesToUuid(await e2ee.deviceId(sign.key));
      if (id !== null && !out.includes(id)) out.push(id);
    }
    return out;
  }
}
