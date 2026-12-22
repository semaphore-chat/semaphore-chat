/**
 * The channel editor's Permissions tab (#848 C4 U3a part 2, #1306): Private, the roles that can see a private
 * channel, the presets over the channel's overwrites (Normal, Read-only, Announcement; Custom for a set no preset
 * makes, with a plain summary) and a way into the advanced editor. Read-only and Announcement ask which roles may
 * post; roles ranked at or above the user keep what the preset would take from them, as locked "kept automatically"
 * entries; a preset that would deny an action the user does not hold is unavailable, with why. Anything that changes
 * who sees the channel says so in words. A view: the editor owns the draft and saves it with its Save.
 */
import { useState, type JSX } from 'react';
import { splitView, stateOf, type PresetOverwrite } from '@semaphore-chat/shared';
import { Alert, Checkbox, ListRow, Pill, RadioGroup, Skeleton, Stack, Switch, Text, type RadioOption } from '../../../../kit';
import {
  actionLabel,
  buildDraft,
  canTurnOffAttach,
  defaultPosters,
  chooseCard,
  presetMissing,
  selectableRole,
  summarizeOverwrites,
  type ChannelPresetData,
  type PresetCard,
} from '../../../../data/channelAdmin';
import {
  VIEW,
  accessDraftFromRows,
  audienceText,
  controlLock,
  draftSet,
  nameList,
  sameRows,
  setRowState,
  type AccessDraft,
  type LockContext,
} from '../../../../data/channelAccessDraft';
import { AdvancedPermissions } from './AdvancedPermissions';

const CARDS: readonly { id: PresetCard; label: string; description: string }[] = [
  { id: 'NORMAL', label: 'Normal', description: 'Everyone can talk.' },
  { id: 'READ_ONLY', label: 'Read-only', description: 'Everyone reads. Only chosen roles post or react.' },
  { id: 'ANNOUNCEMENT', label: 'Announcement', description: 'Only chosen roles post. Everyone can react.' },
];

/** What making a channel private keeps of its list. An older server does not count it. */
function listKept(count: number | undefined): string {
  if (count === 0) return 'No one already on its list keeps seeing it.';
  if (count === 1) return '1 person already on its list keeps seeing it.';
  return `${count === undefined ? 'People' : `${count} people`} already on its list keep seeing it.`;
}

export interface ChannelPermissionsPanelProps {
  data: ChannelPresetData;
  isPrivate: boolean;
  /** Whether the channel is private as stored. */
  wasPrivate: boolean;
  onPrivateChange(value: boolean): void;
  /** Null until the stored preset has loaded. */
  draft: AccessDraft | null;
  onDraftChange(draft: AccessDraft): void;
  /** The stored rows the draft started from. */
  storedRows: readonly PresetOverwrite[];
  /** Whether the user sees the channel now. */
  canView: boolean;
  voice: boolean;
  disabled?: boolean;
}

export function ChannelPermissionsPanel({
  data,
  isPrivate,
  wasPrivate,
  onPrivateChange,
  draft,
  onDraftChange,
  storedRows,
  canView,
  voice,
  disabled = false,
}: ChannelPermissionsPanelProps): JSX.Element {
  const [advanced, setAdvanced] = useState(false);
  const viewSupported = data.overridableActions?.includes(VIEW) === true;
  const privacy = (
    <Switch
      label="Private channel"
      description={viewSupported ? 'Only people you add and roles you choose can see it.' : 'Only members you add can see it.'}
      checked={isPrivate}
      onChange={onPrivateChange}
      // How it is saved depends on what the server says it accepts
      disabled={disabled || data.status !== 'success'}
    />
  );
  if (data.status === 'error') {
    return (
      <Stack gap="lg">
        {privacy}
        <Alert severity="danger" action={{ label: 'Try again', onClick: data.refetch }}>
          Couldn&apos;t load this channel&apos;s permissions.
        </Alert>
      </Stack>
    );
  }
  if (data.status === 'pending' || draft === null) {
    return (
      <Stack gap="lg">
        {privacy}
        <div role="status" aria-label="Loading the channel's permissions">
          <Skeleton shape="text" lines={4} />
        </div>
      </Stack>
    );
  }

  const { roles, actor, stored } = data;
  const set = draftSet(draft, stored, storedRows, roles, actor);
  const context: LockContext = { actor, roles, storedRows, canView, isPrivate };
  // The rows the draft amounts to for View, or everything once the advanced editor has made it
  const viewRows = draft.rows ?? draft.view;
  const viewChanged = !sameRows(splitView(set.rows).view, splitView(storedRows).view);
  const privacyChanged = isPrivate !== wasPrivate;
  const newlyAllowed = roles.filter(
    (role) =>
      stateOf(set.rows, { targetType: 'ROLE', roleId: role.id }, VIEW) === 'allow' &&
      stateOf(storedRows, { targetType: 'ROLE', roleId: role.id }, VIEW) !== 'allow',
  );
  // Who gets to read what was posted before
  const history = isPrivate
    ? newlyAllowed.length > 0 && `People with ${nameList(newlyAllowed.map((role) => role.name))} can read everything already posted.`
    : privacyChanged && 'Anyone who can see it can read everything already posted.';
  const audience = audienceText(set.rows, isPrivate, roles);
  const audienceNote =
    privacyChanged || viewChanged ? (
      <Alert severity="warning">
        <span style={{ overflowWrap: 'anywhere' }}>
          {`After you save: ${audience}`}
          {privacyChanged && isPrivate && ` ${listKept(data.keptOnListCount)} The instance owner always sees it.`}
          {history && ` ${history}`}
        </span>
      </Alert>
    ) : viewSupported && (isPrivate || splitView(set.rows).view.length > 0) ? (
      <Text tone="secondary" as="p">
        <span style={{ overflowWrap: 'anywhere' }}>{audience}</span>
      </Text>
    ) : null;

  if (advanced) {
    return (
      <Stack gap="lg">
        <AdvancedPermissions
          rows={draft.rows ?? set.rows}
          onChange={(rows) => onDraftChange(accessDraftFromRows(rows, roles, actor))}
          onBack={() => setAdvanced(false)}
          context={context}
          overridableActions={data.overridableActions}
          voice={voice}
          keptRoleIds={set.keptRoleIds}
          disabled={disabled}
          audience={audienceNote}
        />
      </Stack>
    );
  }

  const built = draft.rows ? null : buildDraft(draft, roles, actor);
  const autoIds = new Set(built?.autoAllowedRoleIds ?? []);
  const showCustom = stored.preset === 'CUSTOM' || draft.card === 'CUSTOM';
  const cards = showCustom ? [...CARDS, { id: 'CUSTOM' as const, label: 'Custom', description: 'Set with the advanced permissions.' }] : CARDS;
  const seeRole = (roleId: string, on: boolean) => {
    const role = roles.find((entry) => entry.id === roleId)!;
    const next = setRowState(viewRows, role, VIEW, on ? 'allow' : 'inherit');
    onDraftChange(draft.rows ? accessDraftFromRows(next, roles, actor) : { ...draft, view: next });
  };
  const options: RadioOption[] = cards.map((card) => {
    if (card.id === 'MODS_ONLY' || card.id === 'CUSTOM') return { value: card.id, label: card.label, description: card.description, disabled: card.id !== draft.card };
    const missing = presetMissing(card.id, actor);
    return {
      value: card.id,
      label: card.label,
      description: missing.length > 0 ? `You need ${missing.map(actionLabel).join(', ').toLowerCase()} to use this.` : card.description,
      disabled: missing.length > 0,
    };
  });

  const choose = (value: string) => {
    const card = value as PresetCard;
    if (card === 'MODS_ONLY' || card === 'CUSTOM') return;
    const posters = (card === 'READ_ONLY' || card === 'ANNOUNCEMENT') && draft.postRoleIds.length === 0 ? defaultPosters(roles, actor) : draft.postRoleIds;
    onDraftChange({ view: draft.view, ...chooseCard(draft, card, posters) });
  };
  const togglePoster = (roleId: string, on: boolean) =>
    onDraftChange({ ...draft, rows: undefined, postRoleIds: on ? [...draft.postRoleIds, roleId] : draft.postRoleIds.filter((id) => id !== roleId) });

  const showPosters = draft.card === 'READ_ONLY' || draft.card === 'ANNOUNCEMENT';
  const pickable = roles.filter((role) => selectableRole(role, actor));
  const kept = roles.filter((role) => !selectableRole(role, actor) && (autoIds.has(role.id) || set.rows.some((o) => o.roleId === role.id && o.allow.some((a) => a !== VIEW))));

  return (
    <Stack gap="lg">
      {privacy}
      {audienceNote}
      {viewSupported && isPrivate && (
        <Stack gap="sm">
          <Text variant="section" tone="secondary" as="h3">
            Roles that can see this channel
          </Text>
          {roles.map((role) => {
            const lock = controlLock(context, role, VIEW);
            const checked = stateOf(viewRows, { targetType: 'ROLE', roleId: role.id }, VIEW) === 'allow';
            const locked = lock.disabled || (!checked && lock.blocked.includes('allow'));
            return (
              <Checkbox
                key={role.id}
                label={role.name}
                description={locked ? lock.reason : undefined}
                checked={checked}
                onChange={(on) => seeRole(role.id, on)}
                disabled={disabled || locked}
              />
            );
          })}
          <Text variant="meta" tone="secondary" as="p">
            Add single people in Private channels. A role you choose can read everything already posted.
          </Text>
        </Stack>
      )}
      <RadioGroup label="Channel type" value={draft.card} onChange={choose} options={options} disabled={disabled} />
      {draft.card === 'CUSTOM' && (
        <Stack gap="xs">
          <Text variant="section" tone="secondary" as="h3">
            Current overwrites
          </Text>
          {summarizeOverwrites(set.rows, roles).map((line) => (
            <Text key={line} tone="secondary" as="p">
              <span style={{ overflowWrap: 'anywhere' }}>{line}</span>
            </Text>
          ))}
          <Text variant="meta" tone="secondary" as="p">
            {viewSupported ? 'Choosing a preset above replaces these, except who can see the channel.' : 'Choosing a preset above replaces these.'}
          </Text>
        </Stack>
      )}
      {showPosters && (
        <Stack gap="sm">
          <Text variant="section" tone="secondary" as="h3">
            Roles that can post
          </Text>
          {pickable.length === 0 && kept.length === 0 && (
            <Text tone="secondary" as="p">
              No roles ranked below yours. Only you and the roles above you will post.
            </Text>
          )}
          {pickable.map((role) => (
            <Checkbox
              key={role.id}
              label={role.name}
              checked={draft.postRoleIds.includes(role.id)}
              onChange={(on) => togglePoster(role.id, on)}
              disabled={disabled}
            />
          ))}
          {kept.length > 0 && (
            <Stack gap="xs" direction="row" wrap>
              {kept.map((role) => (
                <Pill key={role.id} tone="neutral" size="sm" icon="Lock">
                  {`${role.name}, kept automatically`}
                </Pill>
              ))}
            </Stack>
          )}
          {kept.length > 0 && (
            <Text variant="meta" tone="secondary" as="p">
              Roles ranked at or above yours keep posting.
            </Text>
          )}
        </Stack>
      )}
      {draft.card === 'NORMAL' && (
        <Switch
          label="Members can attach files"
          checked={draft.membersCanAttach}
          onChange={(membersCanAttach) => onDraftChange({ ...draft, rows: undefined, membersCanAttach })}
          disabled={disabled || (draft.membersCanAttach && !canTurnOffAttach(actor))}
        />
      )}
      <ListRow
        size="lg"
        primary="Advanced permissions"
        secondary={draft.card === 'CUSTOM' || splitView(set.rows).view.some((r) => r.deny.length > 0) ? 'Custom' : 'Same as the preset'}
        onClick={() => setAdvanced(true)}
        chevron
      />
    </Stack>
  );
}
