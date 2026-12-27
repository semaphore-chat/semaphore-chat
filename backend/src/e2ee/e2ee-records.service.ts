import {
  BadRequestException,
  ForbiddenException,
  Injectable,
  Logger,
  NotFoundException,
} from '@nestjs/common';
import { E2eeDeviceStatus, Prisma } from '@prisma/client';
import { e2ee, ErrorCode, ServerEvents } from '@semaphore-chat/shared';
import { POST_TRANSACTION } from '@/common/utils/file-release.utils';
import { RoomName } from '@/common/utils/room-name.util';
import { assertNotBlockedInDm } from '@/common/utils/user-block.utils';
import { DatabaseService } from '@/database/database.service';
import { InstanceService } from '@/instance/instance.service';
import { WebsocketService } from '@/websocket/websocket.service';
import {
  changesFullException,
  changeStaleException,
  peopleNotReadyException,
  sessionNotOnDeviceException,
  signerUnknownException,
  tooManyChangesException,
} from './e2ee-chat.errors';
import {
  lockDirectMessageForRecord,
  lockE2eeUsersAndLists,
} from './e2ee-lock.util';
import {
  E2EE_APP_ROLE,
  E2EE_LAST_OFF_NUMBER,
  E2EE_MAX_CHANGES_PER_DAY,
  E2EE_MAX_RECORDS,
  E2EE_READY_WITHIN_DAYS,
  E2EE_RECORD_OFF,
  E2EE_RECORD_ON,
} from './e2ee.constants';
import { DmEncryptionDto } from './e2ee-records.dto';
import { e2eeOffException, listConflictException } from './e2ee.errors';

const DAY_MS = 24 * 60 * 60 * 1000;
/** Where a record's number, signer and signing device start. */
const NUMBER_AT = 19;
const SIGNER_AT = 55;
const DEVICE_AT = 71;

/** A stored list as it was when checked: its place and head. */
interface ListHead {
  userId: string;
  generation: bigint;
  head: Uint8Array;
}

/**
 * The lists of those who signed a record of the request, checked, with the
 * entries of the devices those records name.
 */
interface CheckedLists {
  heads: ListHead[];
  /** By user id, every generation, oldest first. */
  lists: Map<string, e2ee.DeviceList[]>;
}

const LIST_ORDER: Prisma.E2eeDeviceListOrderByWithRelationInput[] = [
  { userId: 'asc' },
  { generation: 'asc' },
];

/** What storing one request's records ended with. */
interface Outcome {
  /** Every record of the DM now. */
  log: DmEncryptionDto;
  stored: number;
  /** Why the records after the stored ones weren't taken. */
  refusal?: (log: DmEncryptionDto) => Error;
}

interface StoredRecord {
  number: bigint;
  kind: number;
  bytes: Uint8Array;
  hash: Uint8Array;
  encrypted: boolean;
  createdAt: Date;
}

const toDto = (
  rows: { bytes: Uint8Array; createdAt: Date }[],
): DmEncryptionDto => ({
  records: rows.map((row) => e2ee.bytesToBase64Url(row.bytes)),
  times: rows.map((row) => row.createdAt.toISOString()),
});

/** The on/off records of a two-person DM. */
@Injectable()
export class E2eeRecordsService {
  private readonly logger = new Logger(E2eeRecordsService.name);

  constructor(
    private readonly databaseService: DatabaseService,
    private readonly instanceService: InstanceService,
    private readonly websocketService: WebsocketService,
  ) {}

  async getRecords(callerId: string, dmId: string): Promise<DmEncryptionDto> {
    await this.members(this.databaseService, dmId, callerId);
    const rows = await this.databaseService.dmEncryptionChange.findMany({
      where: { directMessageGroupId: dmId },
      orderBy: { number: 'asc' },
      select: { bytes: true, createdAt: true },
    });
    return toDto(rows);
  }

  /**
   * Takes records one by one: a new one, or several the server has lost. Those
   * before the first refused one stay stored. A record that is stored already
   * counts as taken.
   */
  async postRecords(
    callerId: string,
    sessionId: string,
    dmId: string,
    encoded: string[],
  ): Promise<DmEncryptionDto> {
    const inputs = encoded.map((value) => {
      const bytes = e2ee.base64UrlToBytes(value);
      if (bytes === null || bytes.length < DEVICE_AT + 16) {
        throw new BadRequestException('This record is damaged');
      }
      return bytes;
    });
    const { memberIds, isGroup } = await this.members(
      this.databaseService,
      dmId,
      callerId,
    );
    const { encryptedDms } = await this.instanceService.getSettings();

    const signers = [
      ...new Set(
        inputs.map((bytes) =>
          e2ee.bytesToUuid(bytes.subarray(SIGNER_AT, DEVICE_AT)),
        ),
      ),
    ].filter((id) => id !== null && memberIds.includes(id)) as string[];

    const devices = new Set(
      inputs.map((bytes) =>
        e2ee.bytesToUuid(bytes.subarray(DEVICE_AT, DEVICE_AT + 16)),
      ),
    );

    // Lists are read, and every signature on them checked, before the
    // transaction, so no lock is held for that. Lists that changed in between
    // are read once more
    let outcome: Outcome | null = null;
    for (let attempt = 1; outcome === null; attempt++) {
      const checked = await this.checkLists(signers, devices);
      outcome = await this.databaseService.$transaction(
        async (tx) => {
          if (!(await lockDirectMessageForRecord(tx, dmId))) {
            throw new NotFoundException('Direct message not found');
          }
          // Read again under the lock: an account can be deleted meanwhile
          const now = await this.members(tx, dmId, callerId);
          if (isGroup || now.memberIds.length !== 2) {
            throw peopleNotReadyException([]);
          }
          const newest = await lockE2eeUsersAndLists(tx, memberIds);
          if (newest === null) {
            throw new NotFoundException('User not found');
          }
          const changed = await this.changedList(tx, signers, checked);
          if (changed) {
            if (attempt > 1) {
              throw listConflictException(
                changed.userId,
                Number(changed.generation),
                e2ee.readHead(changed.head)!,
              );
            }
            return null;
          }
          return this.store(tx, {
            callerId,
            sessionId,
            dmId,
            memberIds,
            listed: new Set(memberIds.filter((id) => newest.get(id))),
            lists: checked.lists,
            encryptedDms,
            inputs,
          });
        },
        { ...POST_TRANSACTION, timeout: 30_000 },
      );
    }

    if (outcome.stored > 0) {
      this.websocketService.sendToRooms(
        memberIds.map((id) => RoomName.user(id)),
        ServerEvents.DM_ENCRYPTION_CHANGED,
        { directMessageGroupId: dmId },
      );
      this.logger.log(
        `DM ${dmId} has ${outcome.log.records.length} encryption record(s)`,
      );
    }
    if (outcome.refusal) throw outcome.refusal(outcome.log);
    return outcome.log;
  }

  /** The DM's members; the caller must be one. */
  private async members(
    db: Prisma.TransactionClient,
    dmId: string,
    callerId: string,
  ): Promise<{ memberIds: string[]; isGroup: boolean }> {
    const group = await db.directMessageGroup.findUnique({
      where: { id: dmId },
      select: { isGroup: true, members: { select: { userId: true } } },
    });
    const ids = [
      ...new Set(group?.members.map((member) => member.userId)),
    ].sort();
    if (!group || !ids.includes(callerId)) {
      throw new ForbiddenException('You are not a member of this DM group', {
        description: 'Forbidden',
        errorCode: ErrorCode.FORBIDDEN,
      });
    }
    return { memberIds: ids, isGroup: group.isGroup };
  }

  private async store(
    tx: Prisma.TransactionClient,
    {
      callerId,
      sessionId,
      dmId,
      memberIds,
      listed,
      lists,
      encryptedDms,
      inputs,
    }: {
      callerId: string;
      sessionId: string;
      dmId: string;
      memberIds: string[];
      /** The members who have a list. */
      listed: Set<string>;
      lists: CheckedLists['lists'];
      encryptedDms: boolean;
      inputs: Uint8Array[];
    },
  ): Promise<Outcome> {
    const rows: StoredRecord[] = await tx.dmEncryptionChange.findMany({
      where: { directMessageGroupId: dmId },
      orderBy: { number: 'asc' },
      select: {
        number: true,
        kind: true,
        bytes: true,
        hash: true,
        encrypted: true,
        createdAt: true,
      },
    });
    let stored = 0;
    let callerDevice: string | null = null;
    /** The records the caller signed in the last day. */
    let today: number | null = null;
    const stop = (refusal: (log: DmEncryptionDto) => Error): Outcome => ({
      log: toDto(rows),
      stored,
      refusal,
    });
    const refuse = (error: Error) => stop(() => error);
    const stale = () => stop(changeStaleException);

    for (const bytes of inputs) {
      const number = e2ee.readU32BE(bytes, NUMBER_AT);
      const existing = rows[number - 1];
      if (existing) {
        if (e2ee.equal(existing.bytes, bytes)) continue;
        return stale();
      }
      if (number !== rows.length + 1) return stale();

      if (stored === 0) {
        await assertNotBlockedInDm(tx, callerId, dmId);
        callerDevice = await this.callerDevice(tx, callerId, sessionId);
      }

      const previous = rows.at(-1);
      const read = await e2ee.readRecord(bytes, {
        chat: e2ee.uuidToBytes(dmId) as e2ee.ChatId,
        people: [
          e2ee.userIdFromUuid(memberIds[0])!,
          e2ee.userIdFromUuid(memberIds[1])!,
        ],
        previous: previous
          ? ({
              number: Number(previous.number),
              hash: previous.hash,
            } as e2ee.Record)
          : null,
        lists: [...lists.values()].flat(),
      });
      if ('outcome' in read) {
        if (read.outcome === 'waiting') return stop(signerUnknownException);
        // Step 2 is the place in the chain
        if (read.step === 2) return stale();
        this.logger.warn(
          `Record refused: ${read.outcome} at step ${read.step}: ${read.reason}`,
        );
        return refuse(
          new BadRequestException(
            read.outcome === 'tooNew'
              ? 'This record uses a newer version of the format'
              : 'This record is damaged',
          ),
        );
      }
      if (read.rawKind !== E2EE_RECORD_ON && read.rawKind !== E2EE_RECORD_OFF) {
        return refuse(
          new BadRequestException('This kind of record is not supported yet'),
        );
      }
      if (
        read.number > E2EE_MAX_RECORDS ||
        (read.rawKind === E2EE_RECORD_OFF && read.number > E2EE_LAST_OFF_NUMBER)
      ) {
        return refuse(changesFullException());
      }

      const signerId = e2ee.bytesToUuid(read.user)!;
      // Handing back what the other person signed doesn't count
      if (signerId === callerId) {
        today ??= await tx.dmEncryptionChange.count({
          where: {
            directMessageGroupId: dmId,
            userId: callerId,
            createdAt: { gt: new Date(Date.now() - DAY_MS) },
          },
        });
        if (today >= E2EE_MAX_CHANGES_PER_DAY) {
          return refuse(tooManyChangesException());
        }
        today++;
      }
      let encrypted = true;
      if (read.rawKind === E2EE_RECORD_ON) {
        const first = !rows.some((row) => row.kind === E2EE_RECORD_ON);
        if (first && !encryptedDms) return refuse(e2eeOffException());
        // A record of this device may be a change made now; any other one
        // may be handed back, and asks only for a device of each person
        const own =
          signerId === callerId &&
          e2ee.bytesToUuid(read.device) === callerDevice;
        const notReady = await this.notReady(
          tx,
          memberIds,
          listed,
          first && own,
          callerId,
        );
        if (notReady.length > 0) {
          return refuse(peopleNotReadyException(notReady));
        }
      } else {
        // An "off" by a device that isn't active now changes nothing
        const newest = lists.get(signerId)?.at(-1);
        const counts =
          newest !== undefined &&
          (await e2ee.recordSwitch(read, newest)) === 'off';
        encrypted = counts ? false : (previous?.encrypted ?? false);
      }

      const row = {
        number: BigInt(read.number),
        kind: read.rawKind,
        bytes: Uint8Array.from(bytes),
        hash: Uint8Array.from(read.hash),
        encrypted,
      };
      const { createdAt } = await tx.dmEncryptionChange.create({
        data: {
          ...row,
          directMessageGroupId: dmId,
          userId: signerId,
        },
        select: { createdAt: true },
      });
      rows.push({ ...row, createdAt });
      stored++;
    }
    return { log: toDto(rows), stored };
  }

  /** The app device the caller's session stands on. */
  private async callerDevice(
    tx: Prisma.TransactionClient,
    userId: string,
    sessionId: string,
  ): Promise<string> {
    const device = await tx.e2eeDevice.findFirst({
      where: {
        userId,
        sessionId,
        role: E2EE_APP_ROLE,
        status: E2eeDeviceStatus.LISTED,
      },
      select: { id: true },
    });
    if (!device) throw sessionNotOnDeviceException();
    return device.id;
  }

  private async checkLists(
    userIds: string[],
    devices: Set<string | null>,
  ): Promise<CheckedLists> {
    const rows = await this.databaseService.e2eeDeviceList.findMany({
      where: { userId: { in: userIds } },
      orderBy: LIST_ORDER,
      select: { userId: true, generation: true, head: true, entries: true },
    });
    const lists: CheckedLists['lists'] = new Map();
    for (const row of rows) {
      const list = await e2ee.readList(
        e2ee.userIdFromUuid(row.userId)!,
        row.entries,
      );
      if ('outcome' in list) {
        this.logger.error(
          `Stored device list is damaged: step ${list.step}: ${list.reason}`,
        );
        throw new Error('Stored device list is damaged');
      }
      // A record's device is looked up entry by entry, under the lock: leave
      // only the entries it can match
      const entries: e2ee.ListEntry[] = [];
      for (const entry of list.entries) {
        const sign = e2ee.checkSignKey(entry.bytes.subarray(46, 78));
        if (!sign.ok) continue;
        const id = e2ee.bytesToUuid(await e2ee.deviceId(sign.key));
        if (devices.has(id)) entries.push(entry);
      }
      lists.set(row.userId, [
        ...(lists.get(row.userId) ?? []),
        { ...list, entries },
      ]);
    }
    return { heads: rows, lists };
  }

  /**
   * A stored list that isn't as it was checked, or undefined. Read under the
   * User row locks, which every list change takes.
   */
  private async changedList(
    tx: Prisma.TransactionClient,
    userIds: string[],
    { heads }: CheckedLists,
  ): Promise<ListHead | undefined> {
    const rows = await tx.e2eeDeviceList.findMany({
      where: { userId: { in: userIds } },
      orderBy: LIST_ORDER,
      select: { userId: true, generation: true, head: true },
    });
    // Lists are never taken away while their account exists
    return rows.find(
      (row, index) =>
        heads[index]?.userId !== row.userId ||
        heads[index].generation !== row.generation ||
        !e2ee.equal(heads[index].head, row.head),
    );
  }

  /**
   * Who can't take part: without an active app device on their newest list,
   * or, for a chat's first "on" made now, without one used lately. The
   * caller's own device is in use now. The device rows follow the lists: they
   * are written with them.
   */
  private async notReady(
    tx: Prisma.TransactionClient,
    userIds: string[],
    listed: Set<string>,
    lately: boolean,
    callerId: string,
  ): Promise<string[]> {
    const since = new Date(Date.now() - E2EE_READY_WITHIN_DAYS * DAY_MS);
    const notReady: string[] = [];
    for (const userId of userIds) {
      const ready =
        listed.has(userId) &&
        ((lately && userId === callerId) ||
          (await tx.e2eeDevice.count({
            where: {
              userId,
              role: E2EE_APP_ROLE,
              status: E2eeDeviceStatus.LISTED,
              ...(lately ? { lastUsedAt: { gt: since } } : {}),
            },
          })) > 0);
      if (!ready) notReady.push(userId);
    }
    return notReady;
  }
}
