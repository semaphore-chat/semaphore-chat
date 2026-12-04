/**
 * Instance admin > Invites (#848 C4): the instance's invite links, with the classic page's filters, stats, create
 * dialog (with the community auto-join list) and delete confirmation. Creating needs `CREATE_INSTANCE_INVITE` (or the
 * community's own invite right, which the server checks); deleting needs `DELETE_INSTANCE_INVITE`.
 */
import { useEffect, useMemo, useState, type JSX } from 'react';
import {
  Alert,
  Button,
  CardGrid,
  Checkbox,
  Dialog,
  Icon,
  IconButton,
  ListRow,
  Pill,
  SelectField,
  Stack,
  Table,
  Text,
  TextField,
  useConfirmDestructive,
  useToasts,
  useWidthRange,
  type TableRow,
} from '../../../../kit';
import {
  INVITE_EXPIRY_CHOICES,
  INVITE_PRESETS,
  inviteDate,
  inviteMatches,
  statusLabel,
  useCreateInstanceInvite,
  useDeleteInstanceInvite,
  useInstanceInvites,
  useInviteTargets,
  usesLabel,
  type AdminInvite,
  type AdminInviteFilters,
  type AdminInviteState,
} from '../../../../data/adminInvites';
import { inviteUrl } from '../../../../data/communityInvites';
import type { AdminInvitesRights } from '../../../../data/instanceAdmin';
import { copyToClipboard } from '../../../../utils/clipboard';
import { getErrorMessage } from '../../../../utils/format';
import { logger } from '../../../../utils/logger';
import { AdminHeading, EmptyLine, FilterRow, LoadError, LoadingRows, NoAccess, StatTile } from './parts';

const STATUS_OPTIONS = [
  { value: 'all', label: 'All statuses' },
  { value: 'active', label: 'Active' },
  { value: 'expired', label: 'Expired' },
  { value: 'exhausted', label: 'Exhausted' },
  { value: 'disabled', label: 'Disabled' },
];

const USAGE_OPTIONS = [
  { value: 'all', label: 'Any usage' },
  { value: 'unused', label: 'Unused' },
  { value: 'partial', label: 'Partly used' },
  { value: 'exhausted', label: 'Used up' },
];

const STATUS_TONE: Record<AdminInviteState, 'positive' | 'warning' | 'danger' | 'neutral'> = {
  active: 'positive',
  expired: 'warning',
  exhausted: 'warning',
  disabled: 'danger',
};

function useCopyInvite(): (code: string) => Promise<void> {
  const toasts = useToasts();
  return async (code: string) => {
    try {
      await copyToClipboard(inviteUrl(code));
      toasts.show({ id: 'admin-invite-copied', tone: 'positive', message: 'Invite link copied' });
    } catch (error) {
      logger.error('Failed to copy the invite link:', error);
      toasts.show({ id: 'admin-invite-copied', tone: 'danger', message: "Couldn't copy the link." });
    }
  };
}

function CreateInviteDialog({ open, onClose }: { open: boolean; onClose(): void }): JSX.Element {
  const { create, creating } = useCreateInstanceInvite();
  const { communities, invitable, loading } = useInviteTargets(open);
  const copy = useCopyInvite();
  const [maxUses, setMaxUses] = useState('');
  const [expiry, setExpiry] = useState('604800000');
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  /** Whether this opening has seeded the ticks from the invitable communities. */
  const [seeded, setSeeded] = useState(false);
  const [created, setCreated] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setMaxUses('');
    setExpiry('604800000');
    setPicked(new Set());
    setSeeded(false);
    setCreated(null);
    setFailure(null);
  }, [open]);

  // Tick where the user may invite (the server refuses the whole invite over any other), once per opening.
  useEffect(() => {
    if (!open || loading || seeded) return;
    setPicked(new Set(invitable.map((community) => community.id)));
    setSeeded(true);
  }, [open, loading, invitable, seeded]);

  const close = () => {
    if (creating) return;
    onClose();
  };

  const toggleCommunity = (communityId: string, on: boolean) =>
    setPicked((was) => {
      const next = new Set(was);
      if (on) next.add(communityId);
      else next.delete(communityId);
      return next;
    });

  const submit = async () => {
    setFailure(null);
    try {
      const code = await create({
        maxUses: maxUses.trim() === '' ? null : Number(maxUses),
        validForMs: expiry === 'never' ? null : Number(expiry),
        communityIds: [...picked],
      });
      setCreated(code);
      await copy(code);
    } catch (error) {
      logger.error('Failed to create an invite:', error);
      setFailure(getErrorMessage(error, "Couldn't create the invite. Try again."));
    }
  };

  return (
    <Dialog
      open={open}
      onClose={close}
      title={created === null ? 'Create instance invite' : 'Your invite link'}
      description={
        created === null
          ? 'New users can register with the link and join the communities you pick.'
          : 'Send this link to the people you want to invite. It was copied to your clipboard.'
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
          {failure !== null && <Alert severity="danger">{failure}</Alert>}
          <TextField
            label="Max uses"
            value={maxUses}
            onChange={(value) => setMaxUses(value.replace(/\D/g, ''))}
            helper="Leave empty for no limit."
            placeholder="No limit"
          />
          <SelectField label="Expires after" value={expiry} onChange={setExpiry} options={[...INVITE_EXPIRY_CHOICES]} />
          <Stack gap="xs" direction="row" wrap>
            {INVITE_PRESETS.map((preset) => (
              <Button
                key={preset.id}
                variant="soft"
                size="sm"
                onClick={() => {
                  setMaxUses(preset.maxUses === null ? '' : String(preset.maxUses));
                  setExpiry(preset.validForMs === null ? 'never' : String(preset.validForMs));
                }}
              >
                {preset.label}
              </Button>
            ))}
          </Stack>
          <Stack gap="xs">
            <Text variant="name" as="h4">
              Communities to auto-join
            </Text>
            <Text variant="small" tone="secondary">
              New users join the communities you tick. You can only tick communities where you can invite people.
            </Text>
            {loading ? (
              <Text tone="secondary">Loading communities…</Text>
            ) : communities.length === 0 ? (
              <Text tone="secondary">No communities yet. New users join the instance only.</Text>
            ) : (
              <Stack gap="xs">
                {communities.map((community) => {
                  const invitableHere = invitable.some((entry) => entry.id === community.id);
                  return (
                    <Checkbox
                      key={community.id}
                      label={community.name}
                      description={invitableHere ? community.description ?? undefined : 'You cannot invite to this community.'}
                      checked={picked.has(community.id)}
                      disabled={!invitableHere}
                      onChange={(on) => toggleCommunity(community.id, on)}
                    />
                  );
                })}
              </Stack>
            )}
          </Stack>
        </Stack>
      ) : (
        <Text>
          <span style={{ overflowWrap: 'anywhere' }}>{inviteUrl(created)}</span>
        </Text>
      )}
    </Dialog>
  );
}

export function InvitesSection({ rights, onBack }: { rights: AdminInvitesRights; onBack: () => void }): JSX.Element {
  const { invites, query } = useInstanceInvites(rights.read);
  const { remove } = useDeleteInstanceInvite();
  const copy = useCopyInvite();
  const toasts = useToasts();
  const phone = useWidthRange() === 'phone';
  const asRows = useWidthRange() !== 'wide';
  const [filters, setFilters] = useState<AdminInviteFilters>({ status: 'all', usage: 'all' });
  const [creating, setCreating] = useState(false);
  const [target, setTarget] = useState<AdminInvite | null>(null);
  const { communities } = useInviteTargets(rights.read && !query.isPending);

  const communityName = (communityId: string) =>
    communities.find((community) => community.id === communityId)?.name ?? 'Unknown community';

  const shown = useMemo(() => invites.filter((invite) => inviteMatches(invite, filters)), [invites, filters]);
  const stats = {
    total: invites.length,
    active: invites.filter((invite) => invite.state === 'active').length,
    expired: invites.filter((invite) => invite.state === 'expired').length,
    uses: invites.reduce((total, invite) => total + invite.uses, 0),
  };

  const confirm = useConfirmDestructive({
    title: target ? `Delete invite ${target.code}?` : 'Delete this invite?',
    description:
      target && target.uses > 0
        ? `The link stops working at once. It has been used ${target.uses} ${target.uses === 1 ? 'time' : 'times'}.`
        : 'The link stops working at once. People who already joined stay.',
    confirmLabel: 'Delete invite',
    run: async () => {
      if (target !== null) await remove(target.code);
    },
    errorMessage: (error) => {
      logger.error('Failed to delete an invite:', error);
      return getErrorMessage(error, "Couldn't delete the invite. Try again.");
    },
    onDone: () => {
      if (target !== null) toasts.show({ id: 'admin-invite-deleted', tone: 'positive', message: `Deleted ${target.code}` });
      setTarget(null);
    },
  });

  if (!rights.read) return <NoAccess title="Invites" onBack={onBack} />;

  const askDelete = (invite: AdminInvite) => {
    setTarget(invite);
    confirm.request();
  };

  const actions = (invite: AdminInvite) => (
    <>
      <IconButton
        icon="Copy"
        label={`Copy invite link ${invite.code}`}
        size={phone ? 'md' : 'sm'}
        disabled={invite.state !== 'active'}
        onClick={() => void copy(invite.code)}
      />
      {rights.remove && (
        <IconButton
          icon="Trash2"
          label={`Delete invite ${invite.code}`}
          size={phone ? 'md' : 'sm'}
          onClick={() => askDelete(invite)}
        />
      )}
    </>
  );

  const expiryText = (invite: AdminInvite) => (invite.validUntil === null ? 'Never expires' : inviteDate(invite.validUntil));
  const communitiesText = (invite: AdminInvite) =>
    invite.communityIds.length === 0 ? 'None' : invite.communityIds.map(communityName).join(', ');

  let body: JSX.Element;
  if (query.isPending) {
    body = <LoadingRows label="Loading invites" rows={4} />;
  } else if (query.isError && invites.length === 0) {
    body = <LoadError title="Invites" onRetry={() => void query.refetch()} />;
  } else if (invites.length === 0) {
    body = <EmptyLine>No invites yet. Create one to let people join the instance.</EmptyLine>;
  } else if (shown.length === 0) {
    body = <EmptyLine>No invites match these filters.</EmptyLine>;
  } else if (asRows) {
    body = (
      <div role="list" aria-label="Instance invites">
        {shown.map((invite) => (
          <div role="listitem" key={invite.id}>
            <ListRow
              size="lg"
              primary={invite.code}
              secondary={`${usesLabel(invite)} · ${expiryText(invite)} · Joined: ${communitiesText(invite)}`}
              muted={invite.state !== 'active'}
              trailing={
                <>
                  <Pill size="sm" tone={STATUS_TONE[invite.state]}>
                    {statusLabel(invite.state)}
                  </Pill>
                  {actions(invite)}
                </>
              }
            />
          </div>
        ))}
      </div>
    );
  } else {
    const rows: TableRow[] = shown.map((invite) => ({
      id: invite.id,
      cells: {
        code: (
          <Stack gap="xs">
            <Text variant="name">{invite.code}</Text>
            <Text variant="small" tone="secondary">
              {invite.creatorName ?? 'Deleted user'}
            </Text>
          </Stack>
        ),
        uses: usesLabel(invite),
        status: (
          <Pill size="sm" tone={STATUS_TONE[invite.state]}>
            {statusLabel(invite.state)}
          </Pill>
        ),
        expires: expiryText(invite),
        communities: <Text truncate>{communitiesText(invite)}</Text>,
        actions: <Stack gap="xs" direction="row">{actions(invite)}</Stack>,
      },
    }));
    body = (
      <Table
        label="Instance invites"
        columns={[
          { id: 'code', header: 'Invite' },
          { id: 'uses', header: 'Uses' },
          { id: 'status', header: 'Status' },
          { id: 'expires', header: 'Expires' },
          { id: 'communities', header: 'Auto-join' },
          { id: 'actions', header: 'Actions', align: 'end' },
        ]}
        rows={rows}
      />
    );
  }

  return (
    <Stack gap="lg">
      <AdminHeading title="Invites" description="Every invite that lets someone join the instance." />
      <CardGrid>
        <StatTile label="Invites" value={stats.total} display={stats.total.toLocaleString()} icon="Link" />
        <StatTile label="Active" value={stats.active} display={stats.active.toLocaleString()} icon="CircleCheck" />
        <StatTile label="Expired" value={stats.expired} display={stats.expired.toLocaleString()} icon="TriangleAlert" />
        <StatTile label="Uses" value={stats.uses} display={stats.uses.toLocaleString()} icon="Users" />
      </CardGrid>
      <FilterRow>
        <SelectField
          label="Status"
          value={filters.status}
          onChange={(value) => setFilters((was) => ({ ...was, status: value as AdminInviteFilters['status'] }))}
          options={STATUS_OPTIONS}
        />
        <SelectField
          label="Usage"
          value={filters.usage}
          onChange={(value) => setFilters((was) => ({ ...was, usage: value as AdminInviteFilters['usage'] }))}
          options={USAGE_OPTIONS}
        />
      </FilterRow>
      <Stack gap="sm" direction="row" wrap>
        <Stack fill align="start" gap="xs">
          <Text tone="secondary">{`${shown.length} of ${invites.length} invites`}</Text>
        </Stack>
        {rights.create && (
          <Button variant="primary" startIcon={<Icon name="Plus" size="sm" />} onClick={() => setCreating(true)}>
            Create invite
          </Button>
        )}
      </Stack>
      {body}
      <CreateInviteDialog open={creating} onClose={() => setCreating(false)} />
      {confirm.dialog}
    </Stack>
  );
}
