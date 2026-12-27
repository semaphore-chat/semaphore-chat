import {
  BadRequestException,
  ConflictException,
  ForbiddenException,
  HttpException,
  HttpStatus,
  Injectable,
  Logger,
  NotFoundException,
} from '@nestjs/common';
import { Cron, CronExpression } from '@nestjs/schedule';
import { e2ee, ErrorCode } from '@semaphore-chat/shared';
import { E2eeDeviceStatus, Prisma } from '@prisma/client';
import { assertNotBlockedInDm } from '@/common/utils/user-block.utils';
import { DatabaseService } from '@/database/database.service';
import {
  lockDirectMessageForE2ee,
  lockE2eeUsersAndLists,
  type LockedE2eeListRow,
} from './e2ee-lock.util';
import { newestRecord } from './e2ee-dm.util';
import {
  E2EE_MAX_MISSING_KEYS,
  E2EE_MAX_NEW_KEYS_PER_DAY,
  E2EE_SEALED_KEY_BYTES,
  E2EE_UNUSED_KEY_DAYS,
} from './e2ee.constants';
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
import { keyStaleException, listConflictException } from './e2ee.errors';
import { E2eeService } from './e2ee.service';

const CLEANUP_BATCH = 100;
const DAY_MS = 24 * 60 * 60 * 1000;
const ENTRY_KIND_REMOVE = 3;
const ROLE_APP = 1;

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
   * people's newest lists, under the DM, User and list locks. Refused between
   * blocked people, and after E2EE_MAX_NEW_KEYS_PER_DAY new keys. A repeat of
   * a stored key answers as before and stores nothing.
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

    // Everything cheap comes before any list is read
    const memberIds = await this.twoPersonDm(
      this.databaseService,
      dmId,
      callerId,
    );
    await assertNotBlockedInDm(this.databaseService, callerId, dmId);
    await this.requireDevice(
      this.databaseService,
      callerId,
      sessionId,
      deviceId,
    );
    const otherId = memberIds.find((id) => id !== callerId)!;

    const lockDm = async (tx: Prisma.TransactionClient) => {
      if (!(await lockDirectMessageForE2ee(tx, dmId))) {
        throw new NotFoundException('Direct message not found');
      }
      await this.twoPersonDm(tx, dmId, callerId);
    };
    const stale = async (
      tx: Prisma.TransactionClient,
      rows: Map<string, LockedE2eeListRow>,
    ) =>
      keyStaleException(
        memberIds.map((userId) => ({
          userId,
          head: e2ee.readHead(rows.get(userId)!.head)!,
        })),
        (await newestRecord(tx, dmId))?.number ?? 0,
      );

    const work = async (
      tx: Prisma.TransactionClient,
      listsByUser: Map<string, e2ee.DeviceList>,
    ) => {
      const callerList = listsByUser.get(callerId)!;
      const otherList = listsByUser.get(otherId)!;
      const headsNow = memberIds.map((userId) => ({
        userId,
        head: listsByUser.get(userId)!.head,
      }));

      await this.requireDevice(tx, callerId, sessionId, deviceId);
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
          this.sealsAgree(existing.seals, seals)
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

      const recent = await tx.e2eeSendingKey.count({
        where: {
          directMessageGroupId: dmId,
          userId: callerId,
          deviceId,
          createdAt: { gt: new Date(Date.now() - DAY_MS) },
        },
      });
      if (recent >= E2EE_MAX_NEW_KEYS_PER_DAY) {
        throw new HttpException(
          'Too many new sending keys in this direct message today',
          HttpStatus.TOO_MANY_REQUESTS,
        );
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
    };

    return this.withCheckedLists(
      [callerId, otherId],
      'Both people need a device list',
      work,
      stale,
      lockDm,
    );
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

    let after = Prisma.empty;
    if (query.before !== undefined) {
      const cursorRef = Uint8Array.from(decodeKeyRef(query.before));
      const cursor = await this.databaseService.e2eeSendingKey.findUnique({
        where: { keyRef: cursorRef },
        select: { keyRef: true },
      });
      if (!cursor) {
        throw new BadRequestException('Unknown key ref for before');
      }
      // The cursor's time stays in the database, so no time zone is involved
      const cursorTime = Prisma.sql`(SELECT c."createdAt" FROM "E2eeSendingKey" c WHERE c."keyRef" = ${cursorRef})`;
      after = Prisma.sql`AND (k."createdAt" < ${cursorTime}
        OR (k."createdAt" = ${cursorTime} AND k."keyRef" > ${cursorRef}))`;
    }
    const dmIds = [...new Set(memberships.map((row) => row.groupId))];
    // One seal looked up per key, through the primary key or the
    // (userId, deviceId, keyRef) index. As a NOT EXISTS, Postgres can turn it
    // into a walk over all of the device's seals for every key.
    const rows = await this.databaseService.$queryRaw<
      Array<{ keyRef: Uint8Array; header: Uint8Array }>
    >`
      SELECT k."keyRef", k."header" FROM "E2eeSendingKey" k
      WHERE k."directMessageGroupId" IN (${Prisma.join(dmIds)})
        AND (SELECT true FROM "E2eeSealedKey" s
             WHERE s."keyRef" = k."keyRef" AND s."userId" = ${callerId}
               AND s."deviceId" = ${targetId}) IS NULL
        AND EXISTS (SELECT 1 FROM "E2eeSealedKey" a
             WHERE a."keyRef" = k."keyRef" AND a."userId" = ${callerId}
               AND a."deviceId" IN (${Prisma.join(activeIds)}))
        ${after}
      ORDER BY k."createdAt" DESC, k."keyRef" ASC
      LIMIT ${query.limit ?? E2EE_MAX_MISSING_KEYS}`;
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

    await this.requireSessionDevice(this.databaseService, callerId, sessionId);

    const work = async (
      tx: Prisma.TransactionClient,
      lists: Map<string, e2ee.DeviceList>,
    ) => {
      const active = await this.activeEntries(lists.get(callerId)!);
      if (!active.some((entry) => entry.deviceId === targetId)) {
        throw new BadRequestException(
          'The target device is not active on the caller list',
        );
      }
      await this.activeSessionDevice(tx, callerId, sessionId, active);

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
    };

    try {
      return await this.withCheckedLists(
        [callerId],
        'No device list',
        work,
        this.staleOwnList(callerId),
      );
    } catch (error) {
      // A key's DM was deleted between reading the key and storing its seal
      if (
        error instanceof Prisma.PrismaClientKnownRequestError &&
        error.code === 'P2003'
      ) {
        throw new NotFoundException('Direct message not found');
      }
      throw error;
    }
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

  /** Store the handover note for another own device, once, and announce it. */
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

    await this.requireSessionDevice(this.databaseService, callerId, sessionId);

    const work = async (
      tx: Prisma.TransactionClient,
      lists: Map<string, e2ee.DeviceList>,
    ) => {
      const list = lists.get(callerId)!;
      const active = await this.activeEntries(list);
      const sessionRow = await this.activeSessionDevice(
        tx,
        callerId,
        sessionId,
        active,
      );
      if (!active.some((entry) => entry.deviceId === receiverId)) {
        throw new BadRequestException(
          'The device is not active on the caller list',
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
    };

    const stored = await this.withCheckedLists(
      [callerId],
      'No device list',
      work,
      this.staleOwnList(callerId),
    );
    this.e2eeService.announceHandover(callerId, receiverId);
    return stored;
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
   * Daily clean-up: drops waiting devices whose session is gone, and seals of
   * devices removed on any of a person's lists unless active on the newest
   * one. Devices active when a list was started over keep their seals. Notes
   * go with the list change itself. Unused keys are kept.
   */
  @Cron(CronExpression.EVERY_DAY_AT_5AM)
  async cleanupE2ee(): Promise<void> {
    const waiting = await this.e2eeService.cleanWaitingDevices();
    const seals = await this.cleanRemovedSeals();
    const keys = await this.cleanUnusedKeys();
    this.logger.log(
      `Cleaned up ${waiting} waiting device(s), ${seals} removed seal(s) and ${keys} unused key(s)`,
    );
  }

  /**
   * Deletes sending keys no message names, once they are some days old. The
   * candidates are locked first, so a message being stored keeps its key, and
   * read again after that, so one that was just stored does too.
   */
  private async cleanUnusedKeys(): Promise<number> {
    let deleted = 0;
    for (;;) {
      const count = await this.databaseService.$transaction(async (tx) => {
        const rows = await tx.$queryRaw<{ keyRef: Uint8Array }[]>`
          SELECT k."keyRef" FROM "E2eeSendingKey" k
          WHERE k."createdAt" < (now() AT TIME ZONE 'UTC')
              - make_interval(days => ${E2EE_UNUSED_KEY_DAYS}::int)
            AND NOT EXISTS (
              SELECT 1 FROM "Message" m WHERE m."sealedKeyRef" = k."keyRef")
            AND NOT EXISTS (
              SELECT 1 FROM "MessageSealedReaction" r WHERE r."keyRef" = k."keyRef")
          LIMIT ${CLEANUP_BATCH}
          FOR UPDATE OF k SKIP LOCKED`;
        if (rows.length === 0) return 0;
        const refs = Prisma.join(rows.map((row) => Buffer.from(row.keyRef)));
        return tx.$executeRaw`
          DELETE FROM "E2eeSendingKey" k
          WHERE k."keyRef" IN (${refs})
            AND NOT EXISTS (
              SELECT 1 FROM "Message" m WHERE m."sealedKeyRef" = k."keyRef")
            AND NOT EXISTS (
              SELECT 1 FROM "MessageSealedReaction" r WHERE r."keyRef" = k."keyRef")`;
      });
      deleted += count;
      if (count === 0) return deleted;
    }
  }

  private async cleanRemovedSeals(): Promise<number> {
    let seals = 0;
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
      const listsByUser = new Map<string, Uint8Array[]>();
      for (const row of rows) {
        const lists = listsByUser.get(row.userId) ?? [];
        lists.push(row.entries);
        listsByUser.set(row.userId, lists);
      }
      for (const [userId, [newestBytes, ...olderBytes]] of listsByUser) {
        const user = userIdBytes(userId);
        const newest = await e2ee.readList(user, newestBytes);
        // Without the newest list it is unknown which devices are active
        if ('outcome' in newest) {
          damaged++;
          continue;
        }
        const removed = new Set(await this.removedDeviceIds(newest));
        for (const bytes of olderBytes) {
          const older = await e2ee.readList(user, bytes);
          if ('outcome' in older) {
            damaged++;
            continue;
          }
          for (const id of await this.removedDeviceIds(older)) removed.add(id);
        }
        for (const entry of await this.activeEntries(newest)) {
          removed.delete(entry.deviceId);
        }
        if (removed.size === 0) continue;
        const result = await this.databaseService.e2eeSealedKey.deleteMany({
          where: { userId, deviceId: { in: [...removed] } },
        });
        seals += result.count;
      }
      cursor = userIds[userIds.length - 1];
      if (users.length < CLEANUP_BATCH) break;
    }
    if (damaged > 0) {
      this.logger.warn(`Skipped ${damaged} damaged device list(s)`);
    }
    return seals;
  }

  /** The members of a two-person DM the caller is in. */
  private async twoPersonDm(
    client: Prisma.TransactionClient,
    dmId: string,
    callerId: string,
  ): Promise<string[]> {
    const group = await client.directMessageGroup.findUnique({
      where: { id: dmId },
      select: { isGroup: true },
    });
    const members = await client.directMessageGroupMember.findMany({
      where: { groupId: dmId },
      select: { userId: true },
    });
    const memberIds = [
      ...new Set(members.map((member) => member.userId)),
    ].sort();
    if (!group || !memberIds.includes(callerId)) {
      throw new NotFoundException('Direct message not found');
    }
    if (group.isGroup || memberIds.length !== 2) {
      throw new BadRequestException(
        'Encrypted keys need a two-person direct message',
      );
    }
    return memberIds;
  }

  /** The named device is a listed app device and the session stands on it. */
  private async requireDevice(
    client: Prisma.TransactionClient,
    userId: string,
    sessionId: string,
    deviceId: string,
  ): Promise<void> {
    const row = await client.e2eeDevice.findUnique({
      where: { userId_id: { userId, id: deviceId } },
    });
    if (!row || row.sessionId !== sessionId) {
      throw new BadRequestException(
        'The session does not stand on this device',
        {
          description: 'Bad Request',
          errorCode: ErrorCode.E2EE_SESSION_NOT_ON_DEVICE,
        },
      );
    }
    if (row.role !== ROLE_APP || row.status !== E2eeDeviceStatus.LISTED) {
      throw new BadRequestException(
        'The device is not an active app on the caller list',
      );
    }
  }

  /** The session's device row, if it is a listed app device. */
  private async requireSessionDevice(
    client: Prisma.TransactionClient,
    userId: string,
    sessionId: string,
  ): Promise<{ id: string; signKey: Uint8Array }> {
    const row = await client.e2eeDevice.findFirst({
      where: { userId, sessionId },
      orderBy: { createdAt: 'desc' },
    });
    if (
      !row ||
      row.role !== ROLE_APP ||
      row.status !== E2eeDeviceStatus.LISTED
    ) {
      throw this.notAnActiveSessionDevice();
    }
    return row;
  }

  /** The same, and the signed list has that device with that sign key. */
  private async activeSessionDevice(
    client: Prisma.TransactionClient,
    userId: string,
    sessionId: string,
    active: ActiveEntry[],
  ): Promise<{ id: string; signKey: Uint8Array }> {
    const row = await this.requireSessionDevice(client, userId, sessionId);
    const listed = active.some(
      (entry) =>
        entry.role === 'app' &&
        entry.deviceId === row.id &&
        e2ee.equal(entry.sign, row.signKey),
    );
    if (!listed) throw this.notAnActiveSessionDevice();
    return row;
  }

  private notAnActiveSessionDevice(): BadRequestException {
    return new BadRequestException(
      'The session device is not an active app on the caller list',
    );
  }

  private staleOwnList(userId: string) {
    return (
      _tx: Prisma.TransactionClient,
      rows: Map<string, LockedE2eeListRow>,
    ) => {
      const row = rows.get(userId)!;
      return Promise.resolve(
        listConflictException(
          userId,
          Number(row.generation),
          e2ee.readHead(row.head)!,
        ),
      );
    };
  }

  /**
   * Run `work` in a transaction that holds the people's User and list rows.
   * Their lists are read and every signature checked before it, so no lock is
   * held for that. A list that changed in between is read once more; if it
   * changed again, `stale` is the answer.
   */
  private async withCheckedLists<T>(
    userIds: string[],
    noList: string,
    work: (
      tx: Prisma.TransactionClient,
      lists: Map<string, e2ee.DeviceList>,
    ) => Promise<T>,
    stale: (
      tx: Prisma.TransactionClient,
      rows: Map<string, LockedE2eeListRow>,
    ) => Promise<Error>,
    lockFirst?: (tx: Prisma.TransactionClient) => Promise<void>,
  ): Promise<T> {
    for (let attempt = 1; ; attempt++) {
      const checked = new Map<string, e2ee.DeviceList>();
      for (const userId of userIds) {
        const row = await this.databaseService.e2eeDeviceList.findFirst({
          where: { userId },
          orderBy: { generation: 'desc' },
        });
        if (!row) throw new BadRequestException(noList);
        checked.set(userId, await this.readStoredList(userId, row.entries));
      }
      const outcome = await this.databaseService.$transaction(async (tx) => {
        await lockFirst?.(tx);
        const locked = await lockE2eeUsersAndLists(tx, userIds);
        if (locked === null) throw new NotFoundException('User not found');
        const rows = new Map<string, LockedE2eeListRow>();
        for (const [userId, row] of locked) {
          if (!row) throw new BadRequestException(noList);
          rows.set(userId, row);
        }
        const changed = userIds.some(
          (userId) =>
            !e2ee.equal(
              e2ee.headBytes(checked.get(userId)!.head),
              rows.get(userId)!.head,
            ),
        );
        if (changed) {
          if (attempt > 1) throw await stale(tx, rows);
          return null;
        }
        return { value: await work(tx, checked) };
      });
      if (outcome) return outcome.value;
    }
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

  /** Whether every seal that is both stored and sent is the same. */
  private sealsAgree(
    stored: Array<{ userId: string; deviceId: string; sealed: Uint8Array }>,
    incoming: DecodedSeal[],
  ): boolean {
    const byKey = new Map(
      stored.map((row) => [`${row.userId}:${row.deviceId}`, row.sealed]),
    );
    return incoming.every((seal) => {
      const kept = byKey.get(seal.key);
      return kept === undefined || e2ee.equal(kept, seal.sealed);
    });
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
      if (entry.kind !== ENTRY_KIND_REMOVE) continue;
      const id = e2ee.bytesToUuid(await e2ee.deviceId(entry.subject));
      if (id !== null) out.push(id);
    }
    return out;
  }
}
