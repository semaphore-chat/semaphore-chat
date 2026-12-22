import {
  BadRequestException,
  ConflictException,
  ForbiddenException,
  Injectable,
  NotFoundException,
} from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import {
  Channel,
  ChannelPreset,
  InstanceRole,
  OverwriteTarget,
  Prisma,
  RbacActions,
} from '@prisma/client';
import {
  mergeView,
  type PresetOverwrite,
  splitView,
} from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { PermissionsService } from '@/roles/permissions.service';
import { lockMembershipShared } from '@/channels/channel-lock.util';
import {
  announceChannelChange,
  assertHoldsManagePermissions,
  assertMayStillChangePrivacy,
  assertPrivacyChangeRespectsRanks,
  keepActorListed,
  prepareHiding,
} from '@/channels/channel-privacy.util';
import { ChannelAccessService } from '@/roles/channel-access.service';
import {
  effectiveForRoleSet,
  OVERWRITABLE_ACTIONS,
} from '@/roles/channel-permissions.util';
import { UserEntity } from '@/user/dto/user-response.dto';
import {
  ChannelOverwritesDto,
  ManagedChannelDto,
  ReplaceChannelOverwritesDto,
} from './dto/channel-overwrite.dto';
import {
  ChannelCapabilitiesDto,
  CommunityChannelCapabilitiesDto,
} from './dto/channel-capabilities.dto';
import { overwritesRevision } from './overwrites-revision.util';

const OVERWRITE_SELECT = {
  targetType: true,
  roleId: true,
  allow: true,
  deny: true,
} as const;

/** Targets the API manages; MEMBER rows (data model only) are left alone. */
const API_TARGETS = [OverwriteTarget.EVERYONE, OverwriteTarget.ROLE];

/** How often a save starts over because the channel changed under it. */
const MAX_RETRIES = 3;

type OverwriteRow = Prisma.ChannelPermissionOverwriteGetPayload<{
  select: typeof OVERWRITE_SELECT;
}>;

/** The actions whose allow / inherit / deny differs between two entries. */
function changedActions(
  old: { allow: RbacActions[]; deny: RbacActions[] } | undefined,
  next: { allow: RbacActions[]; deny: RbacActions[] } | undefined,
): RbacActions[] {
  const all = new Set([
    ...(old?.allow ?? []),
    ...(old?.deny ?? []),
    ...(next?.allow ?? []),
    ...(next?.deny ?? []),
  ]);
  return [...all].filter(
    (a) =>
      !!old?.allow.includes(a) !== !!next?.allow.includes(a) ||
      !!old?.deny.includes(a) !== !!next?.deny.includes(a),
  );
}

@Injectable()
export class ChannelPermissionsService {
  constructor(
    private readonly databaseService: DatabaseService,
    private readonly permissionsService: PermissionsService,
    private readonly channelAccessService: ChannelAccessService,
    private readonly websocketService: WebsocketService,
    private readonly eventEmitter: EventEmitter2,
  ) {}

  async getOverwrites(channelId: string): Promise<ChannelOverwritesDto> {
    const channel = await this.databaseService.channel.findUnique({
      where: { id: channelId },
      select: {
        id: true,
        preset: true,
        // channel-visibility: shown to editors, not used for visibility
        isPrivate: true,
        overwrites: {
          where: { targetType: { in: API_TARGETS } },
          select: OVERWRITE_SELECT,
          orderBy: { createdAt: 'asc' },
        },
      },
    });
    if (!channel) throw new NotFoundException('Channel not found');
    return {
      channelId: channel.id,
      preset: channel.preset,
      // channel-visibility: shown to editors, not used for visibility
      isPrivate: channel.isPrivate,
      overwrites: channel.overwrites,
      revision: overwritesRevision(channel.preset, channel.overwrites),
      overridableActions: [...OVERWRITABLE_ACTIONS],
      keptOnListCount:
        await this.channelAccessService.listedViewerCount(channelId),
    };
  }

  /**
   * Management listing: every channel in the community with its overwrites,
   * including channels the caller can't view (lockout safeguard).
   */
  async listForManagement(communityId: string): Promise<ManagedChannelDto[]> {
    const channels = await this.databaseService.channel.findMany({
      where: { communityId },
      select: {
        id: true,
        name: true,
        type: true,
        // channel-visibility: shown to managers, not used for visibility
        isPrivate: true,
        position: true,
        preset: true,
        overwrites: {
          where: { targetType: { in: API_TARGETS } },
          select: OVERWRITE_SELECT,
          orderBy: { createdAt: 'asc' },
        },
      },
      orderBy: [{ type: 'asc' }, { position: 'asc' }, { createdAt: 'asc' }],
    });
    return channels.map((c) => ({
      channelId: c.id,
      name: c.name,
      type: c.type,
      // channel-visibility: shown to managers, not used for visibility
      isPrivate: c.isPrivate,
      position: c.position,
      preset: c.preset,
      overwrites: c.overwrites,
      revision: overwritesRevision(c.preset, c.overwrites),
    }));
  }

  /**
   * Replaces the channel's EVERYONE/ROLE overwrites atomically, and with them,
   * when `isPrivate` is sent, its privacy.
   */
  async replaceOverwrites(
    channelId: string,
    dto: ReplaceChannelOverwritesDto,
    actor: UserEntity,
  ): Promise<ChannelOverwritesDto> {
    const channel = await this.databaseService.channel.findUnique({
      where: { id: channelId },
      select: { id: true, communityId: true },
    });
    if (!channel) throw new NotFoundException('Channel not found');

    const sent = dto.overwrites
      .map((o) => ({
        targetType: o.targetType,
        roleId: o.roleId ?? null,
        allow: o.allow,
        deny: o.deny,
      }))
      // An overwrite that changes nothing is not stored.
      .filter((o) => o.allow.length > 0 || o.deny.length > 0);
    // One switch decides what everyone sees: the channel's privacy. Checked on
    // what was sent, before stored View entries are put back.
    if (
      sent.some(
        (o) =>
          o.targetType === OverwriteTarget.EVERYONE &&
          [...o.allow, ...o.deny].includes(RbacActions.READ_CHANNEL),
      )
    ) {
      throw new BadRequestException(
        'EVERYONE can’t be allowed or denied View: make the channel private instead',
      );
    }
    const privacyServices = {
      permissionsService: this.permissionsService,
      channelAccessService: this.channelAccessService,
    };
    let viewChanged = false;
    let privacyChanged = false;
    let updated: Channel | null = null;

    // Validation compares against what is stored, so the write only happens
    // if that is still stored: otherwise start over against the new state.
    let written = false;
    for (let attempt = 0; !written && attempt <= MAX_RETRIES; attempt++) {
      const stored = await this.readStored(this.databaseService, channelId);
      // The privacy is not in the revision: an editor that changes it with a
      // PATCH first would refuse its own save. A change under this save is
      // caught under the lock and ends here on the next attempt.
      if (
        (dto.expectedRevision != null &&
          dto.expectedRevision !== stored.revision) ||
        (dto.expectedIsPrivate != null &&
          dto.expectedIsPrivate !== stored.private)
      ) {
        break;
      }
      // An editor that doesn't know View must not wipe it: keep what is stored
      const rows =
        dto.includesView === true
          ? sent
          : (mergeView(
              sent as PresetOverwrite[],
              stored.overwrites as PresetOverwrite[],
            ) as typeof sent);
      const targetRoleIds = [
        ...new Set(rows.flatMap((r) => (r.roleId ? [r.roleId] : []))),
      ];
      viewChanged =
        overwritesRevision(
          ChannelPreset.CUSTOM,
          splitView(stored.overwrites).view,
        ) !== overwritesRevision(ChannelPreset.CUSTOM, splitView(rows).view);
      // channel-visibility: the change asked for; judged by ChannelAccessService
      const toPrivate = dto.isPrivate ?? stored.private;
      privacyChanged = toPrivate !== stored.private;
      const hiding = privacyChanged && toPrivate;
      const notOwner = actor.role !== InstanceRole.OWNER;
      // What PATCH requires to change privacy, on top of the guard's
      if (privacyChanged && notOwner) {
        await assertHoldsManagePermissions(
          privacyServices,
          actor.id,
          channel.communityId,
        );
      }
      const positions = await this.validate(
        channel.communityId,
        channelId,
        rows,
        actor,
        stored.overwrites,
        toPrivate,
        hiding,
      );

      written = await this.databaseService.$transaction(async (tx) => {
        // Serializes saves of this channel until commit
        await tx.$queryRaw`SELECT "id" FROM "Channel" WHERE "id" = ${channelId} FOR UPDATE`;
        const judgesView = (viewChanged || privacyChanged) && notOwner;
        // A kick of the saver waits (users and memberships before roles).
        // Hiding it writes their list row, so their membership comes first.
        if (judgesView || hiding) {
          await lockMembershipShared(tx, actor.id, channel.communityId);
        }
        // Their right to change privacy, before anything is written
        if (privacyChanged && notOwner) {
          await assertMayStillChangePrivacy(
            privacyServices,
            tx,
            actor.id,
            channelId,
          );
        }
        if (judgesView) {
          await this.channelAccessService.lockUserRoles(
            tx,
            actor.id,
            channel.communityId,
          );
        }
        // A role delete locks the role, then its overwrite rows: take the
        // roles first too. One deleted meanwhile is for validation to report.
        if (targetRoleIds.length > 0) {
          const locked = await tx.$queryRaw<{ id: string }[]>`
            SELECT "id" FROM "Role"
            WHERE "id" IN (${Prisma.join(targetRoleIds)})
              AND "communityId" = ${channel.communityId}
            ORDER BY "id"
            FOR KEY SHARE`;
          if (locked.length !== targetRoleIds.length) return false;
        }
        const now = await this.readStored(tx, channelId);
        // Nor may the privacy the View rules were judged with have changed
        if (
          now.revision !== stored.revision ||
          now.private !== stored.private
        ) {
          return false;
        }
        // Nor may the ranks the check relied on have moved
        if (
          positions &&
          (await this.positionsMoved(tx, channel.communityId, positions))
        ) {
          return false;
        }

        if (privacyChanged && notOwner) {
          await assertPrivacyChangeRespectsRanks(
            privacyServices,
            {
              toPrivate,
              channelId,
              communityId: channel.communityId,
              actorId: actor.id,
              overwrites: rows,
            },
            tx,
          );
        }
        // Again under the lock: the saver may have lost the channel meanwhile
        if (judgesView) {
          await this.assertKeepsView(
            channelId,
            actor.id,
            { overwrites: rows, private: toPrivate },
            hiding,
            tx,
          );
        }
        // Who had what is read before anything below writes
        const actorSees =
          hiding &&
          (await prepareHiding(privacyServices, tx, channelId, actor.id));

        await tx.channelPermissionOverwrite.deleteMany({
          where: { channelId, targetType: { in: API_TARGETS } },
        });
        if (rows.length > 0) {
          await tx.channelPermissionOverwrite.createMany({
            data: rows.map((r) => ({ ...r, channelId })),
          });
        }
        const row = await tx.channel.update({
          where: { id: channelId },
          data: {
            preset: dto.preset,
            // channel-visibility: written with the overwrites, decides nothing
            ...(privacyChanged ? { isPrivate: toPrivate } : {}),
          },
        });
        if (actorSees) {
          await keepActorListed(tx, channelId, channel.communityId, actor.id);
        }
        updated = privacyChanged ? row : null;
        return true;
      });
    }
    if (!written) {
      throw new ConflictException(
        "The channel's permissions changed, reload and try again",
      );
    }

    // Only the channel's audience hears about it (the community room for a
    // channel everyone sees, otherwise just its viewers). When View or privacy
    // changed, the whole community: whoever lost or gained it must refetch.
    await announceChannelChange(
      {
        channelAccessService: this.channelAccessService,
        websocketService: this.websocketService,
        eventEmitter: this.eventEmitter,
      },
      {
        channelId,
        communityId: channel.communityId,
        resync: true,
        permissionsTo: viewChanged || privacyChanged ? 'community' : 'audience',
        updated,
      },
    );

    return this.getOverwrites(channelId);
  }

  async myCommunityCapabilities(
    userId: string,
    communityId: string,
  ): Promise<CommunityChannelCapabilitiesDto> {
    return {
      communityId,
      channels: await this.channelAccessService.communityCapabilities(
        userId,
        communityId,
      ),
    };
  }

  async myChannelCapabilities(
    userId: string,
    channelId: string,
  ): Promise<ChannelCapabilitiesDto> {
    const caps = await this.channelAccessService.channelCapabilities(
      userId,
      channelId,
    );
    if (!caps) throw new NotFoundException('Channel not found');
    return caps;
  }

  /**
   * The saver sees the channel now, and still would after the save. Hiding it
   * puts them on its member list, so then only the first is asked.
   */
  private async assertKeepsView(
    channelId: string,
    actorId: string,
    change: { overwrites: OverwriteRow[]; private: boolean },
    hiding: boolean,
    database?: Prisma.TransactionClient,
  ): Promise<void> {
    const sees = (proposed: Partial<typeof change>) =>
      this.channelAccessService.viewersAmong(
        channelId,
        [actorId],
        proposed,
        database,
      );
    // One after the other: a transaction has one connection
    if (!(await sees({})).has(actorId)) {
      throw new ForbiddenException(
        'Only people who can see this channel can change who sees it',
      );
    }
    if (!hiding && !(await sees(change)).has(actorId)) {
      throw new ForbiddenException(
        'This would hide the channel from you; keep a role of yours allowed',
      );
    }
  }

  /** The preset and overwrites a save replaces, with their content hash. */
  private async readStored(
    database: Prisma.TransactionClient,
    channelId: string,
  ): Promise<{
    overwrites: OverwriteRow[];
    revision: string;
    private: boolean;
  }> {
    const channel = await database.channel.findUnique({
      where: { id: channelId },
      // channel-visibility: only compared, to notice a change under a save
      select: { preset: true, isPrivate: true },
    });
    if (!channel) throw new NotFoundException('Channel not found');
    const overwrites = await database.channelPermissionOverwrite.findMany({
      where: { channelId, targetType: { in: API_TARGETS } },
      select: OVERWRITE_SELECT,
    });
    return {
      overwrites,
      revision: overwritesRevision(channel.preset, overwrites),
      // channel-visibility: only compared, to notice a change under a save
      private: channel.isPrivate,
    };
  }

  private async positionsMoved(
    database: Prisma.TransactionClient,
    communityId: string,
    seen: Map<string, number>,
  ): Promise<boolean> {
    const roles = await database.role.findMany({
      where: { communityId },
      select: { id: true, position: true },
    });
    const now = new Map(roles.map((r) => [r.id, r.position]));
    return [...seen].some(([id, position]) => now.get(id) !== position);
  }

  /**
   * Refuses a save the actor may not make. Returns the role positions the
   * decision relied on, if it relied on any.
   */
  private async validate(
    communityId: string,
    channelId: string,
    rows: {
      targetType: OverwriteTarget;
      roleId: string | null;
      allow: RbacActions[];
      deny: RbacActions[];
    }[],
    actor: UserEntity,
    existing: OverwriteRow[],
    toPrivate: boolean,
    hiding: boolean,
  ): Promise<Map<string, number> | undefined> {
    let everyoneCount = 0;
    const roleIds = new Set<string>();

    for (const row of rows) {
      if (row.targetType === OverwriteTarget.MEMBER) {
        throw new BadRequestException(
          'Member overwrites are not supported yet',
        );
      }
      if (row.targetType === OverwriteTarget.EVERYONE) {
        if (row.roleId) {
          throw new BadRequestException('An EVERYONE overwrite has no roleId');
        }
        if (++everyoneCount > 1) {
          throw new BadRequestException('Only one EVERYONE overwrite allowed');
        }
      } else {
        if (!row.roleId) {
          throw new BadRequestException('A ROLE overwrite needs a roleId');
        }
        if (roleIds.has(row.roleId)) {
          throw new BadRequestException(
            `Duplicate overwrite for role ${row.roleId}`,
          );
        }
        roleIds.add(row.roleId);
      }
      for (const action of [...row.allow, ...row.deny]) {
        if (!OVERWRITABLE_ACTIONS.has(action)) {
          throw new BadRequestException(
            `${action} can't be overwritten per channel`,
          );
        }
      }
      const denied = new Set(row.deny);
      const both = row.allow.filter((a) => denied.has(a));
      if (both.length > 0) {
        throw new BadRequestException(
          `Actions both allowed and denied: ${both.join(', ')}`,
        );
      }
    }

    if (roleIds.size > 0) {
      const count = await this.databaseService.role.count({
        where: { id: { in: [...roleIds] }, communityId },
      });
      if (count !== roleIds.size) {
        throw new BadRequestException(
          'Every role must belong to the channel’s community',
        );
      }
    }

    if (actor.role === InstanceRole.OWNER) return;

    // Anti-escalation, on the DIFF against what is stored: any entry the
    // actor adds, changes or removes counts, so removing someone else's
    // overwrite needs the same standing as writing it.
    const key = (o: { targetType: OverwriteTarget; roleId: string | null }) =>
      o.targetType === OverwriteTarget.EVERYONE
        ? 'EVERYONE'
        : `ROLE:${o.roleId}`;
    const before = new Map(existing.map((o) => [key(o), o]));
    const after = new Map(rows.map((o) => [key(o), o]));
    const changed: { roleId: string | null; actions: RbacActions[] }[] = [];
    for (const k of new Set([...before.keys(), ...after.keys()])) {
      const old = before.get(k);
      const next = after.get(k);
      const actions = changedActions(old, next);
      if (actions.length > 0) {
        changed.push({ roleId: (old ?? next)!.roleId, actions });
      }
    }
    if (changed.length === 0) return;

    // 1. The actor must hold every action they change. Other actions of the
    // same entry may stay as they are.
    const held = new Set(
      await this.permissionsService.getCommunityActions(actor.id, communityId),
    );
    const missing = [...new Set(changed.flatMap((c) => c.actions))].filter(
      (a) => !held.has(a),
    );
    if (missing.length > 0) {
      throw new ForbiddenException(
        `You can't change permissions you don't have: ${missing.join(', ')}`,
      );
    }

    // Who may change View, and never as a way to hide it from yourself
    const viewChanged = changed.some((c) =>
      c.actions.includes(RbacActions.READ_CHANNEL),
    );
    // Judged on the state the whole save makes
    const proposed = { overwrites: rows, private: toPrivate };
    if (viewChanged) {
      await this.assertKeepsView(channelId, actor.id, proposed, hiding);
    }

    // 2. Role hierarchy (as moderation; lower position = higher rank).
    const changedRoleIds = new Set(
      changed.map((c) => c.roleId).filter((r): r is string => !!r),
    );
    const everyoneChanged = changed.some((c) => c.roleId === null);
    if (changedRoleIds.size === 0 && !everyoneChanged) return;

    // Positions are read before the rank, so a reorder in between shows up
    // as a change at write time.
    const communityRoles = await this.databaseService.role.findMany({
      where: { communityId },
      select: { id: true, name: true, position: true },
    });
    const positions = new Map(communityRoles.map((r) => [r.id, r.position]));
    const { best: actorBest, isTop } = await this.permissionsService.getRank(
      actor.id,
      communityId,
    );

    // 2a. No deny may be written on (or removed from) a role ranked at or
    // above the actor.
    const outranked = communityRoles.filter((r) => {
      if (!changedRoleIds.has(r.id) || r.position > actorBest) return false;
      const old = before.get(`ROLE:${r.id}`);
      const next = after.get(`ROLE:${r.id}`);
      return !!old?.deny.length || !!next?.deny.length;
    });
    if (outranked.length > 0) {
      throw new ForbiddenException(
        `You can only change overwrites for roles below your highest role: ${outranked
          .map((t) => t.name)
          .join(', ')}`,
      );
    }

    // 2b. Judged by effect on real people: no other member ranked at or
    // above the actor (peers included) may lose anything they can do in
    // this channel, computed from the role set each of them actually holds
    // (a deny on a lower role they also hold counts). Holders of the
    // community's top-ranked role are exempt.
    if (isTop) return positions;
    const asInput = (m: Map<string, (typeof existing)[number]>) =>
      [...m.values()].map((o) => ({ ...o, userId: null }));
    const beforeSet = asInput(before);
    const afterSet = asInput(after);
    const users = await this.permissionsService.usersRankedAtOrAbove(
      communityId,
      actorBest,
      actor.id,
    );
    const stripped = new Set<string>();
    for (const roles of users.values()) {
      const was = effectiveForRoleSet(roles, beforeSet);
      const now = effectiveForRoleSet(roles, afterSet);
      for (const action of was) if (!now.has(action)) stripped.add(action);
    }
    // View also depends on the privacy and the member list, which the role
    // sets above don't know: judge it on the people themselves
    stripped.delete(RbacActions.READ_CHANNEL);
    if (viewChanged) {
      const ids = [...users.keys()];
      const [saw, sees] = await Promise.all([
        this.channelAccessService.viewersAmong(channelId, ids),
        this.channelAccessService.viewersAmong(channelId, ids, proposed),
      ]);
      if ([...saw].some((id) => !sees.has(id))) {
        stripped.add(RbacActions.READ_CHANNEL);
      }
    }
    if (stripped.size > 0) {
      throw new ForbiddenException(
        `This would remove ${[...stripped].join(', ')} from roles above yours; add allows for them or ask an admin`,
      );
    }
    return positions;
  }
}
