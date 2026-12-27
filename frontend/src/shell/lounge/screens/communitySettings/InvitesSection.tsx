/**
 * Community settings > Invites (C4 U3a): the community's invite links (the server's community-scoped list, #685),
 * each with its uses, when it expires and who made it; Copy link, and Delete for its creator or whoever may delete
 * any invite here. "Create invite" asks Discord's two questions (expire after, max uses) and shows the new link.
 * Everything acts at once: there is no unsaved bar.
 */
import { useState, type JSX } from 'react';
import {
  Alert,
  Button,
  Dialog,
  Icon,
  IconButton,
  ListRow,
  Pill,
  SelectField,
  Skeleton,
  Stack,
  Table,
  Text,
  useConfirmDestructive,
  useToasts,
  useWidthRange,
  type TableRow,
} from '../../../../kit';
import {
  DEFAULT_INVITE_EXPIRY_MS,
  INVITE_EXPIRY_OPTIONS,
  INVITE_MAX_USES_OPTIONS,
  canDeleteInvite,
  inviteUrl,
  useCommunityInvites,
  useCreateInvite,
  useDeleteInvite,
  type CommunityInvite,
} from '../../../../data/communityInvites';
import { useCurrentUser } from '../../../../hooks/useCurrentUser';
import { copyToClipboard } from '../../../../utils/clipboard';
import { logger } from '../../../../utils/logger';
import { SectionHeading } from '../settings/parts';
import { CustomLinkCard } from './CustomLinkCard';

const relative = new Intl.RelativeTimeFormat(undefined, { numeric: 'auto' });

/** Pure: "in 3 days", "in 5 hours", "in 20 minutes" (the largest whole unit). */
export function fromNow(at: Date, now: number): string {
  const minutes = Math.max(1, Math.round((at.getTime() - now) / 60_000));
  if (minutes < 60) return relative.format(minutes, 'minute');
  const hours = Math.round(minutes / 60);
  if (hours < 24) return relative.format(hours, 'hour');
  return relative.format(Math.round(hours / 24), 'day');
}

/** Pure: when the invite stops working, as the list says it. */
export function expiryText(invite: CommunityInvite, now: number): string {
  switch (invite.state) {
    case 'disabled':
      return 'Turned off';
    case 'expired':
      return 'Expired';
    case 'usedUp':
      return 'Used up';
    case 'active':
      return invite.expiresAt === null ? 'Never expires' : `Expires ${fromNow(invite.expiresAt, now)}`;
  }
}

/** Pure: "3 uses", "3 of 10 uses". */
export function usesText(invite: Pick<CommunityInvite, 'uses' | 'maxUses'>): string {
  const noun = (n: number) => (n === 1 ? 'use' : 'uses');
  return invite.maxUses === null ? `${invite.uses} ${noun(invite.uses)}` : `${invite.uses} of ${invite.maxUses} ${noun(invite.maxUses)}`;
}

const EXPIRY_SELECT = INVITE_EXPIRY_OPTIONS.map((option) => ({ value: option.ms === null ? 'never' : String(option.ms), label: option.label }));
const MAX_USES_SELECT = INVITE_MAX_USES_OPTIONS.map((uses) => ({
  value: uses === null ? 'none' : String(uses),
  label: uses === null ? 'No limit' : `${uses} ${uses === 1 ? 'use' : 'uses'}`,
}));

function useCopyInvite(): (code: string) => Promise<void> {
  const toasts = useToasts();
  return async (code: string) => {
    try {
      await copyToClipboard(inviteUrl(code));
      toasts.show({ id: 'invite-copied', tone: 'positive', message: 'Invite link copied' });
    } catch (error) {
      logger.error('Failed to copy the invite link:', error);
      toasts.show({ id: 'invite-copied', tone: 'danger', message: "Couldn't copy the link. Copy it from the list instead." });
    }
  };
}

function CreateInviteDialog({ communityId, open, onClose }: { communityId: string; open: boolean; onClose(): void }): JSX.Element {
  const { create, creating } = useCreateInvite(communityId);
  const copy = useCopyInvite();
  const [expiry, setExpiry] = useState(String(DEFAULT_INVITE_EXPIRY_MS));
  const [maxUses, setMaxUses] = useState('none');
  const [created, setCreated] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);

  const close = () => {
    onClose();
    setCreated(null);
    setFailed(false);
    setExpiry(String(DEFAULT_INVITE_EXPIRY_MS));
    setMaxUses('none');
  };
  const submit = async () => {
    setFailed(false);
    try {
      setCreated(
        await create({
          expiresInMs: expiry === 'never' ? null : Number(expiry),
          maxUses: maxUses === 'none' ? null : Number(maxUses),
        }),
      );
    } catch (error) {
      logger.error('Failed to create an invite:', error);
      setFailed(true);
    }
  };

  return (
    <Dialog
      open={open}
      onClose={() => {
        if (!creating) close();
      }}
      title={created === null ? 'Create an invite' : 'Your invite link'}
      description={
        created === null
          ? 'Anyone with the link can join this community.'
          : 'Send this link to the people you want to invite.'
      }
      actions={
        created === null ? (
          <>
            <Button variant="ghost" onClick={close} disabled={creating}>
              Cancel
            </Button>
            <Button variant="primary" onClick={() => void submit()} loading={creating}>
              Create invite
            </Button>
          </>
        ) : (
          <>
            <Button variant="ghost" onClick={close}>
              Done
            </Button>
            <Button variant="primary" startIcon={<Icon name="Copy" size="sm" />} onClick={() => void copy(created)}>
              Copy link
            </Button>
          </>
        )
      }
    >
      {created === null ? (
        <Stack gap="md">
          <SelectField label="Expire after" value={expiry} onChange={setExpiry} options={EXPIRY_SELECT} />
          <SelectField label="Max number of uses" value={maxUses} onChange={setMaxUses} options={MAX_USES_SELECT} />
          {failed && <Alert severity="danger">Couldn&apos;t create the invite. Try again.</Alert>}
        </Stack>
      ) : (
        <Text>
          <span style={{ overflowWrap: 'anywhere' }}>{inviteUrl(created)}</span>
        </Text>
      )}
    </Dialog>
  );
}

export function InvitesSection({
  communityId,
  deleteInvite,
  deleteAnyInvite,
  editCustomLink,
}: {
  communityId: string;
  /** `DELETE_INVITE` here: delete an invite that names only this community. */
  deleteInvite: boolean;
  /** `DELETE_INSTANCE_INVITE`: delete any invite. */
  deleteAnyInvite: boolean;
  /** `UPDATE_COMMUNITY` and `CREATE_INVITE` here: set, change or turn off the custom link. */
  editCustomLink: boolean;
}): JSX.Element {
  const { invites, query } = useCommunityInvites(communityId);
  const { remove } = useDeleteInvite();
  const { user } = useCurrentUser();
  const copy = useCopyInvite();
  const range = useWidthRange();
  const phone = range === 'phone';
  // The table needs the wide content island; a phone's and compact's are too narrow for five columns: rows there.
  const asRows = range !== 'wide';
  const [creating, setCreating] = useState(false);
  const [target, setTarget] = useState<string | null>(null);
  const confirm = useConfirmDestructive({
    title: 'Delete this invite?',
    description: `The link ending in ${target ?? ''} stops working at once. People who joined with it stay.`,
    confirmLabel: 'Delete invite',
    run: async () => {
      if (target !== null) await remove(target);
    },
    errorMessage: () => "Couldn't delete the invite. Try again.",
  });
  const askDelete = (code: string) => {
    setTarget(code);
    confirm.request();
  };
  const now = query.dataUpdatedAt || Date.now();
  const myId = user?.id ?? null;

  // Inline buttons (no Stack): the table's end-aligned cell lines them up under "Actions".
  const actions = (invite: CommunityInvite) => (
    <>
      <IconButton icon="Copy" label={`Copy invite link ${invite.code}`} size={phone ? 'md' : 'sm'} onClick={() => void copy(invite.code)} />
      {canDeleteInvite(invite, myId, communityId, { community: deleteInvite, instance: deleteAnyInvite }) && (
        <IconButton icon="Trash2" label={`Delete invite ${invite.code}`} size={phone ? 'md' : 'sm'} onClick={() => askDelete(invite.code)} />
      )}
    </>
  );
  const status = (invite: CommunityInvite) =>
    invite.state === 'active' ? (
      <Text tone="secondary">{expiryText(invite, now)}</Text>
    ) : (
      <Pill tone={invite.state === 'expired' ? 'warning' : 'neutral'} size="sm">
        {expiryText(invite, now)}
      </Pill>
    );

  let body: JSX.Element;
  if (query.isPending) {
    body = (
      <div role="status" aria-label="Loading invites">
        <Stack gap="md">
          {[0, 1, 2].map((row) => (
            <Skeleton key={row} shape="text" lines={2} />
          ))}
        </Stack>
      </div>
    );
  } else if (query.isError && invites.length === 0) {
    body = (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void query.refetch() }}>
        Couldn&apos;t load the invites.
      </Alert>
    );
  } else if (invites.length === 0) {
    body = <Text tone="secondary">No invites yet. Create one to bring people in.</Text>;
  } else if (asRows) {
    body = (
      <Stack gap="xs">
        {invites.map((invite) => (
          <ListRow
            key={invite.code}
            size="lg"
            primary={invite.code}
            secondary={`${invite.creatorName ?? 'Deleted user'} · ${usesText(invite)} · ${expiryText(invite, now)}`}
            muted={invite.state !== 'active'}
            trailing={actions(invite)}
          />
        ))}
      </Stack>
    );
  } else {
    const rows: TableRow[] = invites.map((invite) => ({
      id: invite.code,
      cells: {
        code: <Text variant="name">{invite.code}</Text>,
        creator: <Text truncate>{invite.creatorName ?? 'Deleted user'}</Text>,
        uses: usesText(invite),
        expires: status(invite),
        actions: actions(invite),
      },
    }));
    body = (
      <Table
        label="Invites"
        columns={[
          { id: 'code', header: 'Invite' },
          { id: 'creator', header: 'Created by' },
          { id: 'uses', header: 'Uses' },
          { id: 'expires', header: 'Expires' },
          { id: 'actions', header: 'Actions', align: 'end' },
        ]}
        rows={rows}
      />
    );
  }

  return (
    <Stack gap="lg">
      <SectionHeading title="Invites" description="Anyone with an invite link can join this community." />
      <CustomLinkCard communityId={communityId} canEdit={editCustomLink} />
      <Stack gap="sm" direction="row" wrap>
        <Button variant="primary" startIcon={<Icon name="Plus" size="sm" />} onClick={() => setCreating(true)}>
          Create invite
        </Button>
      </Stack>
      {body}
      <CreateInviteDialog communityId={communityId} open={creating} onClose={() => setCreating(false)} />
      {confirm.dialog}
    </Stack>
  );
}
