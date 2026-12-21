/**
 * The channel editor's Permissions tab (#848 C4 U3a part 2): Private, and the presets over the channel's overwrites
 * (Normal, Read-only, Announcement; Mods only is not built yet; Custom for a stored set no preset makes, with a plain
 * summary). Read-only and Announcement ask which roles may post; roles ranked at or above the user keep what the preset
 * would take from them, as locked "kept automatically" entries; a preset that would deny an action the user does not
 * hold is unavailable, with why. The overwrites are the shared `buildPresetOverwrites`, so what this writes is what the
 * server accepts. A view: the editor owns the draft and saves it with its Save.
 */
import type { JSX } from 'react';
import { Alert, Checkbox, Pill, RadioGroup, Skeleton, Stack, Switch, Text, type RadioOption } from '../../../../kit';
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
  type PresetDraft,
} from '../../../../data/channelAdmin';

const CARDS: readonly { id: PresetCard; label: string; description: string }[] = [
  { id: 'NORMAL', label: 'Normal', description: 'Everyone can talk.' },
  { id: 'READ_ONLY', label: 'Read-only', description: 'Everyone reads. Only chosen roles post or react.' },
  { id: 'ANNOUNCEMENT', label: 'Announcement', description: 'Only chosen roles post. Everyone can react.' },
  { id: 'MODS_ONLY', label: 'Mods only', description: 'Coming soon. Make the channel private for now.' },
];

export interface ChannelPermissionsPanelProps {
  data: ChannelPresetData;
  isPrivate: boolean;
  onPrivateChange(value: boolean): void;
  /** Null until the stored preset has loaded. */
  draft: PresetDraft | null;
  onDraftChange(draft: PresetDraft): void;
  disabled?: boolean;
}

export function ChannelPermissionsPanel({ data, isPrivate, onPrivateChange, draft, onDraftChange, disabled = false }: ChannelPermissionsPanelProps): JSX.Element {
  const privacy = (
    <Switch label="Private channel" description="Only members you add can see it." checked={isPrivate} onChange={onPrivateChange} disabled={disabled} />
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

  const { roles, actor, stored, overwrites } = data;
  const built = buildDraft(draft, roles, actor);
  const autoIds = new Set(built?.autoAllowedRoleIds ?? []);
  const showCustom = stored.preset === 'CUSTOM' || draft.card === 'CUSTOM';
  const cards = showCustom ? [...CARDS, { id: 'CUSTOM' as const, label: 'Custom', description: 'Set with the advanced editor.' }] : CARDS;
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
    onDraftChange(chooseCard(draft, card, posters));
  };
  const togglePoster = (roleId: string, on: boolean) =>
    onDraftChange({ ...draft, postRoleIds: on ? [...draft.postRoleIds, roleId] : draft.postRoleIds.filter((id) => id !== roleId) });

  const showPosters = draft.card === 'READ_ONLY' || draft.card === 'ANNOUNCEMENT';
  const pickable = roles.filter((role) => selectableRole(role, actor));
  const kept = roles.filter((role) => !selectableRole(role, actor) && (autoIds.has(role.id) || built?.overwrites.some((o) => o.roleId === role.id)));

  return (
    <Stack gap="lg">
      {privacy}
      <RadioGroup label="Channel type" value={draft.card} onChange={choose} options={options} disabled={disabled} />
      {draft.card === 'CUSTOM' && (
        <Stack gap="xs">
          <Text variant="section" tone="secondary" as="h3">
            Current overwrites
          </Text>
          {summarizeOverwrites(overwrites, roles).map((line) => (
            <Text key={line} tone="secondary" as="p">
              <span style={{ overflowWrap: 'anywhere' }}>{line}</span>
            </Text>
          ))}
          <Text variant="meta" tone="secondary" as="p">
            Choosing a preset above replaces these.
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
          onChange={(membersCanAttach) => onDraftChange({ ...draft, membersCanAttach })}
          disabled={disabled || (draft.membersCanAttach && !canTurnOffAttach(actor))}
        />
      )}
    </Stack>
  );
}
