/**
 * Community settings > Moderation (#848 C4, M2): the community's active bans and timeouts, each with who it was, why,
 * who did it and when, and the moderation log with a plain-word action filter and pages. Unban and Remove timeout ask
 * first (with an optional reason, as the classic tab) and stay open with the server's refusal. A moderator who may only
 * set timeouts sees the timeout list; the ban list and log follow `VIEW_BAN_LIST` and `VIEW_MODERATION_LOGS`.
 */
import { useState, type JSX } from 'react';
import {
  Alert,
  Avatar,
  Button,
  Dialog,
  Icon,
  ListRow,
  Pill,
  SelectField,
  Skeleton,
  Stack,
  Text,
  TextField,
  personColour,
  useToasts,
  useWidthRange,
} from '../../../../kit';
import {
  MODERATION_ACTIONS,
  MODERATION_LOG_PAGE_SIZE,
  banLength,
  moderationActionLabel,
  moderationDate,
  moderationDay,
  moderationLogDetail,
  moderatorName,
  timeoutRemaining,
  useCommunityBans,
  useCommunityTimeouts,
  useModerationActions,
  useModerationLog,
  type ModerationActionName,
  type ModerationRights,
} from '../../../../data/communityModeration';
import type { CommunityBanDto, CommunityTimeoutDto } from '../../../../api-client/types.gen';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { getErrorMessage } from '../../../../utils/format';
import { logger } from '../../../../utils/logger';
import { SectionHeading } from '../settings/parts';

function PersonAvatar({ userId, name, fileId }: { userId: string; name: string; fileId: string | null }): JSX.Element {
  const { blobUrl } = useAuthenticatedImage(fileId);
  return <Avatar decorative name={name} src={blobUrl ?? undefined} colour={personColour(userId)} size="md" />;
}

function LoadingRows({ label, rows = 3 }: { label: string; rows?: number }): JSX.Element {
  return (
    <div role="status" aria-label={label}>
      <Stack gap="xs">
        {Array.from({ length: rows }, (_, index) => (
          <Skeleton key={index} shape="rect" height="lg" />
        ))}
      </Stack>
    </div>
  );
}

interface Asking {
  kind: 'unban' | 'timeout';
  userId: string;
  name: string;
}

function ReasonDialog({
  asking,
  communityId,
  onClose,
}: {
  asking: Asking;
  communityId: string;
  onClose(): void;
}): JSX.Element {
  const { unban, removeTimeout, unbanning, removing } = useModerationActions(communityId);
  const toasts = useToasts();
  const [reason, setReason] = useState('');
  const [failure, setFailure] = useState<string | null>(null);
  const working = asking.kind === 'unban' ? unbanning : removing;
  const verb = asking.kind === 'unban' ? 'Unban' : 'Remove timeout';
  const done = asking.kind === 'unban' ? `Unbanned ${asking.name}` : `Removed ${asking.name}'s timeout`;

  const close = () => {
    if (working) return;
    setFailure(null);
    onClose();
  };
  const submit = async () => {
    setFailure(null);
    try {
      if (asking.kind === 'unban') await unban(asking.userId, reason.trim() || undefined);
      else await removeTimeout(asking.userId, reason.trim() || undefined);
      toasts.show({ id: 'moderation-done', tone: 'positive', message: done });
      onClose();
    } catch (error) {
      logger.error('Failed to lift a moderation action:', error);
      setFailure(getErrorMessage(error, `Couldn't ${verb.toLowerCase()}. Try again.`));
    }
  };

  return (
    <Dialog
      open
      onClose={close}
      title={asking.kind === 'unban' ? `Unban ${asking.name}?` : `Remove ${asking.name}'s timeout?`}
      description={
        asking.kind === 'unban'
          ? 'They can join the community again with an invite.'
          : 'They can send messages again right away.'
      }
      actions={
        <>
          <Button variant="ghost" onClick={close} disabled={working}>
            Cancel
          </Button>
          <Button variant="danger" onClick={() => void submit()} loading={working}>
            {verb}
          </Button>
        </>
      }
    >
      <Stack gap="md">
        {failure !== null && <Alert severity="danger">{failure}</Alert>}
        <TextField
          label="Reason (optional)"
          value={reason}
          onChange={setReason}
          multiline
          rows={2}
          placeholder={asking.kind === 'unban' ? 'Reason for unbanning' : 'Reason for removing the timeout'}
          disabled={working}
        />
      </Stack>
    </Dialog>
  );
}

function BansList({
  communityId,
  rights,
  onAsk,
}: {
  communityId: string;
  rights: ModerationRights;
  onAsk(asking: Asking): void;
}): JSX.Element {
  const { bans, query } = useCommunityBans(communityId, { enabled: rights.bans });
  const phone = useWidthRange() === 'phone';
  const now = query.dataUpdatedAt || Date.now();
  const active = bans.filter((ban) => ban.active);

  let body: JSX.Element;
  if (query.isPending) {
    body = <LoadingRows label="Loading the ban list" />;
  } else if (query.isError && bans.length === 0) {
    body = (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void query.refetch() }}>
        Couldn&apos;t load the ban list.
      </Alert>
    );
  } else if (active.length === 0) {
    body = <Text tone="secondary">No one is banned.</Text>;
  } else {
    body = (
      <div role="list" aria-label="Banned people">
        {active.map((ban: CommunityBanDto) => (
          <div role="listitem" key={ban.id}>
            <ListRow
              size="lg"
              primary={moderatorName(ban.user)}
              secondary={
                phone
                  ? `${banLength(ban, now)} · ${ban.reason ?? 'No reason'} · ${moderatorName(ban.moderator)} · ${moderationDay(ban.createdAt)}`
                  : `${ban.reason ? `Reason: ${ban.reason}` : 'No reason given'} · Banned by ${moderatorName(ban.moderator)} · ${moderationDate(ban.createdAt)}`
              }
              leading={<PersonAvatar userId={ban.userId} name={moderatorName(ban.user)} fileId={ban.user?.avatarUrl ?? null} />}
              trailing={
                <>
                  {!phone && (
                    <Pill tone={ban.expiresAt === null ? 'neutral' : 'warning'} size="sm">
                      {banLength(ban, now)}
                    </Pill>
                  )}
                  {rights.unban && (
                    <Button
                      variant="soft"
                      size="sm"
                      onClick={() => onAsk({ kind: 'unban', userId: ban.userId, name: moderatorName(ban.user) })}
                    >
                      Unban
                    </Button>
                  )}
                </>
              }
            />
          </div>
        ))}
      </div>
    );
  }

  return (
    <Stack gap="sm">
      <Text variant="name" as="h3">
        Bans
      </Text>
      {body}
    </Stack>
  );
}

function TimeoutsList({
  communityId,
  rights,
  onAsk,
}: {
  communityId: string;
  rights: ModerationRights;
  onAsk(asking: Asking): void;
}): JSX.Element {
  const { timeouts, query } = useCommunityTimeouts(communityId, { enabled: rights.timeouts });
  const phone = useWidthRange() === 'phone';
  const now = query.dataUpdatedAt || Date.now();
  const active = timeouts.filter((timeout: CommunityTimeoutDto) => new Date(timeout.expiresAt).getTime() > now);

  let body: JSX.Element;
  if (query.isPending) {
    body = <LoadingRows label="Loading the timeout list" />;
  } else if (query.isError && timeouts.length === 0) {
    body = (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void query.refetch() }}>
        Couldn&apos;t load the timeout list.
      </Alert>
    );
  } else if (active.length === 0) {
    body = <Text tone="secondary">No active timeouts.</Text>;
  } else {
    body = (
      <div role="list" aria-label="Timed out people">
        {active.map((timeout) => (
          <div role="listitem" key={timeout.id}>
            <ListRow
              size="lg"
              primary={moderatorName(timeout.user)}
              secondary={
                phone
                  ? `${timeoutRemaining(timeout.expiresAt, now)} · ${timeout.reason ?? 'No reason'} · ${moderatorName(timeout.moderator)} · ${moderationDay(timeout.createdAt)}`
                  : `${timeout.reason ? `Reason: ${timeout.reason}` : 'No reason given'} · Timed out by ${moderatorName(timeout.moderator)} · ${moderationDate(timeout.createdAt)}`
              }
              leading={<PersonAvatar userId={timeout.userId} name={moderatorName(timeout.user)} fileId={timeout.user?.avatarUrl ?? null} />}
              trailing={
                <>
                  {!phone && (
                    <Pill tone="warning" size="sm">
                      {timeoutRemaining(timeout.expiresAt, now)}
                    </Pill>
                  )}
                  {rights.removeTimeout && (
                    <Button
                      variant="soft"
                      size="sm"
                      onClick={() => onAsk({ kind: 'timeout', userId: timeout.userId, name: moderatorName(timeout.user) })}
                    >
                      Remove
                    </Button>
                  )}
                </>
              }
            />
          </div>
        ))}
      </div>
    );
  }

  return (
    <Stack gap="sm">
      <Text variant="name" as="h3">
        Timeouts
      </Text>
      {body}
    </Stack>
  );
}

const ACTION_OPTIONS = [{ value: '', label: 'All actions' }, ...MODERATION_ACTIONS.map((action) => ({ value: action, label: moderationActionLabel(action) }))];

function ModerationLog({ communityId }: { communityId: string }): JSX.Element {
  const phone = useWidthRange() === 'phone';
  const [action, setAction] = useState<ModerationActionName | ''>('');
  const [page, setPage] = useState(0);
  const { logs, total, query } = useModerationLog(communityId, {
    action: action === '' ? undefined : action,
    page,
  });
  const pages = Math.max(1, Math.ceil(total / MODERATION_LOG_PAGE_SIZE));

  let body: JSX.Element;
  if (query.isPending) {
    body = <LoadingRows label="Loading the moderation log" rows={4} />;
  } else if (query.isError) {
    body = (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void query.refetch() }}>
        Couldn&apos;t load the moderation log.
      </Alert>
    );
  } else if (logs.length === 0) {
    body = <Text tone="secondary">{action === '' ? 'Nothing has been moderated yet.' : 'No entries for that action.'}</Text>;
  } else {
    body = (
      <>
        <div role="list" aria-label="Moderation log">
          {logs.map((log) => (
            <div role="listitem" key={log.id}>
              <ListRow
                size="lg"
                primary={`${moderationActionLabel(log.action)}${log.targetUser || log.targetUserId ? `: ${moderatorName(log.targetUser)}` : ''}`}
                secondary={`${moderationLogDetail(log)} · By ${moderatorName(log.moderator)} · ${moderationDate(log.createdAt)}`}
                leading={<Icon name="Shield" size="md" tone="secondary" />}
              />
            </div>
          ))}
        </div>
        {pages > 1 && (
          <Stack direction="row" gap="sm" wrap>
            <Button variant="ghost" size={phone ? 'md' : 'sm'} disabled={page === 0} onClick={() => setPage((was) => was - 1)}>
              Previous
            </Button>
            <Text tone="secondary" as="p">
              Page {page + 1} of {pages}
            </Text>
            <Button
              variant="ghost"
              size={phone ? 'md' : 'sm'}
              disabled={page + 1 >= pages}
              onClick={() => setPage((was) => was + 1)}
            >
              Next
            </Button>
          </Stack>
        )}
      </>
    );
  }

  return (
    <Stack gap="sm">
      <Text variant="name" as="h3">
        Moderation log
      </Text>
      <SelectField
        label="Filter by action"
        value={action}
        onChange={(value) => {
          setAction(value as ModerationActionName | '');
          setPage(0);
        }}
        options={ACTION_OPTIONS}
      />
      {body}
    </Stack>
  );
}

export function ModerationSection({ communityId, rights }: { communityId: string; rights: ModerationRights }): JSX.Element {
  const [asking, setAsking] = useState<Asking | null>(null);
  return (
    <Stack gap="lg">
      <SectionHeading
        title="Moderation"
        description="Bans, timeouts and everything moderators have done here."
      />
      {rights.bans && <BansList communityId={communityId} rights={rights} onAsk={setAsking} />}
      {rights.timeouts && <TimeoutsList communityId={communityId} rights={rights} onAsk={setAsking} />}
      {rights.logs && <ModerationLog communityId={communityId} />}
      {asking !== null && <ReasonDialog asking={asking} communityId={communityId} onClose={() => setAsking(null)} />}
    </Stack>
  );
}
