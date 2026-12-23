/**
 * The channel editor's advanced permissions (#1306): deny, inherit or allow each action, for @everyone or one role.
 * A role at a time, so it fits the dialog and a phone. What the user may not change is shown disabled with why
 * (`controlLock`, the server's rules); actions this screen doesn't list stay in the rows. A view: the editor owns the
 * draft and saves it with its Save.
 */
import { useState, type JSX, type ReactNode } from 'react';
import { CHANNEL_ACTION_GROUPS, stateOf, type PresetOverwrite, type PresetRole } from '@semaphore-chat/shared';
import { Alert, Button, Icon, SelectField, Stack, Text, TriState } from '../../../../kit';
import {
  VIEW,
  channelActionLabel,
  controlLock,
  inheritedOutcome,
  nameList,
  rolesAboveToAllow,
  setRowState,
  type LockContext,
} from '../../../../data/channelAccessDraft';
import { ACTION_DESCRIPTIONS, type RbacAction } from '../../../../constants/rbacActions';

export interface AdvancedPermissionsProps {
  /** The drafted rows. */
  rows: readonly PresetOverwrite[];
  onChange(rows: PresetOverwrite[]): void;
  onBack(): void;
  context: LockContext;
  /** What this server accepts; absent from older servers, which have no View. */
  overridableActions?: readonly string[];
  voice: boolean;
  /** Roles a save will give an allow so they lose nothing. */
  keptRoleIds: readonly string[];
  disabled?: boolean;
  /** Who will see the channel: shown under the View row, where it is decided. */
  audience?: ReactNode;
}

const EVERYONE = 'everyone';

export function AdvancedPermissions({
  rows,
  onChange,
  onBack,
  context,
  overridableActions,
  voice,
  keptRoleIds,
  disabled = false,
  audience,
}: AdvancedPermissionsProps): JSX.Element {
  const [targetId, setTargetId] = useState(EVERYONE);
  const roles = [...context.roles].sort((a, b) => a.position - b.position || a.name.localeCompare(b.name));
  // A role deleted meanwhile falls back to @everyone.
  const role: PresetRole | null = roles.find((entry) => entry.id === targetId) ?? null;
  const row = rows.find((r) => (role === null ? r.targetType === 'EVERYONE' : r.roleId === role.id));
  const viewSupported = overridableActions?.includes(VIEW) === true;
  const offered = (action: string) =>
    action === VIEW ? viewSupported && role !== null : (overridableActions?.includes(action) ?? true);
  const groups = CHANNEL_ACTION_GROUPS.filter((group) => voice || !group.voiceOnly)
    .map((group) => ({ ...group, actions: group.actions.filter(offered) }))
    .filter((group) => group.actions.length > 0);
  const shown = groups.flatMap((group) => group.actions);
  const hasHidden = [...(row?.allow ?? []), ...(row?.deny ?? [])].some((action) => !shown.includes(action));
  const clearable = shown.filter(
    (action) => stateOf(rows, role === null ? { targetType: 'EVERYONE' } : { targetType: 'ROLE', roleId: role.id }, action) !== 'inherit' && !controlLock(context, role, action).disabled,
  );

  const options = [
    { value: EVERYONE, label: rows.some((r) => r.targetType === 'EVERYONE') ? '@everyone (custom)' : '@everyone' },
    ...roles.map((entry) => ({ value: entry.id, label: rows.some((r) => r.roleId === entry.id) ? `${entry.name} (custom)` : entry.name })),
  ];
  const keptNames = roles.filter((entry) => keptRoleIds.includes(entry.id)).map((entry) => entry.name);

  return (
    <Stack gap="lg">
      <Stack gap="sm" direction="row">
        <Button variant="ghost" startIcon={<Icon name="ArrowLeft" size="sm" />} onClick={onBack}>
          Back
        </Button>
      </Stack>
      <SelectField label="Permissions for" value={role === null ? EVERYONE : role.id} onChange={setTargetId} options={options} />
      {role === null && (
        <Text tone="secondary" as="p">
          Inherit uses each person&apos;s roles.
          {viewSupported && ' To hide this channel from everyone, turn on Private.'}
        </Text>
      )}
      {groups.map((group) => (
        <Stack key={group.id} gap="xs">
          <Text variant="section" tone="secondary" as="h3">
            {group.label}
          </Text>
          {group.actions.map((action) => {
            const lock = controlLock(context, role, action);
            const above = role === null ? [] : rolesAboveToAllow(context, rows, role, action);
            const control = (
              <TriState
                label={channelActionLabel(action)}
                description={action === VIEW ? 'See the channel and everything in it.' : ACTION_DESCRIPTIONS[action as RbacAction]}
                hint={role === null ? undefined : inheritedOutcome(role, rows, action, context.isPrivate)}
                value={stateOf(rows, role === null ? { targetType: 'EVERYONE' } : { targetType: 'ROLE', roleId: role.id }, action)}
                onChange={(state) => onChange(setRowState(rows, role, action, state))}
                disabled={disabled || lock.disabled}
                blocked={lock.blocked}
                reason={lock.reason}
              />
            );
            return (
              // A new control per target, so a reason asked for on one role does not show on the next
              <Stack key={`${role?.id ?? EVERYONE}:${action}`} gap="xs">
                {control}
                {above.length > 0 && (
                  <Alert
                    severity="warning"
                    action={{
                      label: 'Allow it for them',
                      onClick: () => onChange(above.reduce((next, higher) => setRowState(next, higher, action, 'allow'), [...rows])),
                    }}
                  >
                    <span style={{ overflowWrap: 'anywhere' }}>
                      {`People ranked at or above you who also have ${role!.name} would lose this, so the save would be refused. It can be allowed for ${nameList(above.map((higher) => higher.name))} too.`}
                    </span>
                  </Alert>
                )}
              </Stack>
            );
          })}
          {group.id === 'general' && audience}
        </Stack>
      ))}
      {!shown.includes(VIEW) && audience}
      {hasHidden && (
        <Text tone="secondary" as="p">
          {role === null ? '@everyone' : 'This role'} also has settings this app can&apos;t show.
        </Text>
      )}
      {keptNames.length > 0 && (
        <Text tone="secondary" as="p">
          <span style={{ overflowWrap: 'anywhere' }}>{`Kept for ${keptNames.join(', ')}, which ${keptNames.length === 1 ? 'ranks' : 'rank'} at or above yours.`}</span>
        </Text>
      )}
      <Stack gap="sm" direction="row">
        <Button
          onClick={() => onChange(clearable.reduce((next, action) => setRowState(next, role, action, 'inherit'), [...rows]))}
          disabled={disabled || clearable.length === 0}
        >
          {role === null ? "Clear @everyone's changes" : "Clear this role's changes"}
        </Button>
      </Stack>
    </Stack>
  );
}
