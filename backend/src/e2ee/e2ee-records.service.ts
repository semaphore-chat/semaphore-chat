import {
  BadRequestException,
  ForbiddenException,
  Injectable,
  Logger,
  NotFoundException,
} from '@nestjs/common';
import { E2eeDeviceStatus, Prisma } from '@prisma/client';
import { e2ee, ErrorCode, ServerEvents } from '@semaphore-chat/shared';
import { RoomName } from '@/common/utils/room-name.util';
import { assertNotBlockedInDm } from '@/common/utils/user-block.utils';
import { DatabaseService } from '@/database/database.service';
import { InstanceService } from '@/instance/instance.service';
import { WebsocketService } from '@/websocket/websocket.service';
import {
  changesFullException,
  changeStaleException,
  peopleNotReadyException,
  signerUnknownException,
  tooManyChangesException,
} from './e2ee-chat.errors';
import {
  lockDirectMessageForRecord,
  lockE2eeUsersAndLists,
} from './e2ee-lock.util';
import {
  E2EE_LAST_OFF_NUMBER,
  E2EE_MAX_CHANGES_PER_DAY,
  E2EE_MAX_RECORDS,
  E2EE_READY_WITHIN_DAYS,
  E2EE_RECORD_OFF,
  E2EE_RECORD_ON,
} from './e2ee.constants';
import { DmEncryptionDto } from './e2ee-records.dto';
import { e2eeOffException } from './e2ee.errors';

const DAY_MS = 24 * 60 * 60 * 1000;
/** Where a record's number and signing device start. */
const NUMBER_AT = 19;
const DEVICE_AT = 71;

/** A person of the DM with every list the server has of them. */
interface Person {
  id: string;
  lists: e2ee.DeviceList[];
  /** The newest generation, or null without any list. */
  newest: e2ee.DeviceList | null;
}

/** What storing one request's records ended with. */
interface Outcome {
  /** Every record of the DM now, base64url. */
  records: string[];
  stored: number;
  /** Why the records after the stored ones weren't taken. */
  refusal?: (records: string[]) => Error;
}

interface StoredRecord {
  number: bigint;
  kind: number;
  bytes: Uint8Array;
  hash: Uint8Array;
  encrypted: boolean;
}

const toBase64 = (rows: { bytes: Uint8Array }[]) =>
  rows.map((row) => e2ee.bytesToBase64Url(row.bytes));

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
      select: { bytes: true },
    });
    return { records: toBase64(rows) };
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

    const outcome = await this.databaseService.$transaction(
      async (tx) => {
        if (!(await lockDirectMessageForRecord(tx, dmId))) {
          throw new NotFoundException('Direct message not found');
        }
        // Read again under the lock: an account can be deleted meanwhile
        const now = await this.members(tx, dmId, callerId);
        if (isGroup || now.memberIds.length !== 2) {
          throw peopleNotReadyException([]);
        }
        if ((await lockE2eeUsersAndLists(tx, memberIds)) === null) {
          throw new NotFoundException('User not found');
        }
        return this.store(tx, {
          callerId,
          sessionId,
          dmId,
          memberIds,
          encryptedDms,
          inputs,
        });
      },
      { timeout: 30_000 },
    );

    if (outcome.stored > 0) {
      this.websocketService.sendToRooms(
        memberIds.map((id) => RoomName.user(id)),
        ServerEvents.DM_ENCRYPTION_CHANGED,
        { directMessageGroupId: dmId },
      );
      this.logger.log(
        `DM ${dmId} has ${outcome.records.length} encryption record(s)`,
      );
    }
    if (outcome.refusal) throw outcome.refusal(outcome.records);
    return { records: outcome.records };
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
      encryptedDms,
      inputs,
    }: {
      callerId: string;
      sessionId: string;
      dmId: string;
      memberIds: string[];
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
      },
    });
    // One time for the request's records: a request is one change of the day
    const at = new Date();
    let stored = 0;
    let people: Person[] | null = null;
    let callerDevice: string | null = null;
    const stop = (refusal: (records: string[]) => Error): Outcome => ({
      records: toBase64(rows),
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
        const today = await tx.dmEncryptionChange.findMany({
          where: {
            directMessageGroupId: dmId,
            createdAt: { gt: new Date(at.getTime() - DAY_MS) },
          },
          distinct: ['createdAt'],
          select: { createdAt: true },
        });
        if (today.length >= E2EE_MAX_CHANGES_PER_DAY) {
          throw tooManyChangesException();
        }
      }
      people ??= await this.readPeople(tx, memberIds);

      const previous = rows.at(-1);
      const read = await e2ee.readRecord(bytes, {
        chat: e2ee.uuidToBytes(dmId) as e2ee.ChatId,
        people: [
          e2ee.userIdFromUuid(people[0].id)!,
          e2ee.userIdFromUuid(people[1].id)!,
        ],
        previous: previous
          ? ({
              number: Number(previous.number),
              hash: previous.hash,
            } as e2ee.Record)
          : null,
        lists: people.flatMap((person) => person.lists),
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
      const signer = people.find((person) => person.id === signerId)!;
      let encrypted = true;
      if (read.rawKind === E2EE_RECORD_ON) {
        const first = !rows.some((row) => row.kind === E2EE_RECORD_ON);
        if (first && !encryptedDms) return refuse(e2eeOffException());
        // A change the caller makes now, not one handed back for someone else
        const own =
          signerId === callerId &&
          e2ee.bytesToUuid(read.device) === callerDevice;
        if (own) {
          const notReady = await this.notReady(tx, people, first, {
            userId: callerId,
            deviceId: callerDevice!,
          });
          if (notReady.length > 0) {
            return refuse(peopleNotReadyException(notReady));
          }
        }
      } else {
        // An "off" by a device that isn't active now changes nothing
        const counts =
          signer.newest !== null &&
          (await e2ee.recordSwitch(read, signer.newest)) === 'off';
        encrypted = counts ? false : (previous?.encrypted ?? false);
      }

      const row = {
        number: BigInt(read.number),
        kind: read.rawKind,
        bytes: Uint8Array.from(bytes),
        hash: Uint8Array.from(read.hash),
        encrypted,
      };
      await tx.dmEncryptionChange.create({
        data: {
          ...row,
          directMessageGroupId: dmId,
          userId: signerId,
          createdAt: at,
        },
      });
      rows.push(row);
      stored++;
    }
    return { records: toBase64(rows), stored };
  }

  /** The app device the caller's session stands on. */
  private async callerDevice(
    tx: Prisma.TransactionClient,
    userId: string,
    sessionId: string,
  ): Promise<string> {
    const device = await tx.e2eeDevice.findFirst({
      where: { userId, sessionId, status: E2eeDeviceStatus.LISTED },
      select: { id: true },
    });
    if (!device) {
      throw new BadRequestException(
        'The session does not stand on a device of the caller list',
      );
    }
    return device.id;
  }

  private async readPeople(
    tx: Prisma.TransactionClient,
    userIds: string[],
  ): Promise<Person[]> {
    const people: Person[] = [];
    for (const id of userIds) {
      const rows = await tx.e2eeDeviceList.findMany({
        where: { userId: id },
        orderBy: { generation: 'asc' },
        select: { entries: true },
      });
      const lists: e2ee.DeviceList[] = [];
      for (const row of rows) {
        const list = await e2ee.readList(e2ee.userIdFromUuid(id)!, row.entries);
        if ('outcome' in list) {
          this.logger.error(
            `Stored device list is damaged: step ${list.step}: ${list.reason}`,
          );
          throw new Error('Stored device list is damaged');
        }
        lists.push(list);
      }
      people.push({ id, lists, newest: lists.at(-1) ?? null });
    }
    return people;
  }

  /**
   * Who can't take part: without an active app device, or, for a chat's first
   * "on", without one used lately. The caller's own device is in use now.
   */
  private async notReady(
    tx: Prisma.TransactionClient,
    people: Person[],
    first: boolean,
    caller: { userId: string; deviceId: string },
  ): Promise<string[]> {
    const since = new Date(Date.now() - E2EE_READY_WITHIN_DAYS * DAY_MS);
    const notReady: string[] = [];
    for (const person of people) {
      const active: string[] = [];
      for (const entry of person.newest?.active ?? []) {
        if (entry.role !== 'app') continue;
        active.push(e2ee.bytesToUuid(await e2ee.deviceId(entry.sign))!);
      }
      const callers =
        person.id === caller.userId && active.includes(caller.deviceId);
      const ready = first
        ? callers ||
          (await tx.e2eeDevice.count({
            where: {
              userId: person.id,
              id: { in: active },
              status: E2eeDeviceStatus.LISTED,
              lastUsedAt: { gt: since },
            },
          })) > 0
        : active.length > 0;
      if (!ready) notReady.push(person.id);
    }
    return notReady;
  }
}
