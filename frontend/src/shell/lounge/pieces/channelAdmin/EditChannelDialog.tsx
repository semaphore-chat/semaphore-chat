/**
 * The channel editor (#848 C4 U3a part 2), from the Channels section's Edit and the channel list's gear: General (the
 * name), Permissions (Private and the presets, for someone the server lets manage this channel's permissions:
 * `caps.managePermissions`) and Webhooks (a text channel, with `MANAGE_WEBHOOKS`). Save sends what changed in General
 * and Permissions; Webhooks act at once. A bottom sheet on a phone.
 *
 * The draft starts from the channel as it was when the editor opened (and the preset as it loads, following reloads
 * until the user edits it), and only what differs from that is sent: a rename or preset change someone else makes meanwhile is not undone by fields this
 * user did not touch. The privacy it started from is the one stored with the permissions, and an untouched switch
 * follows it. A save refused because someone else changed the permissions keeps both changes (`rebaseDraft`). Mount it with a fresh `key` each time it opens (`useChannelEditor`).
 */
import { useCallback, useEffect, useId, useState, type JSX } from 'react';
import { Alert, Button, SelectField, Stack, Tabs, Text, TextField, tabElementId, useConfirmDestructive } from '../../../../kit';
import {
  CHANNEL_NAME_MAX,
  ChannelSaveError,
  channelNameError,
  channelNameTaken,
  channelSaveMessage,
  channelUpdateBody,
  slowmodeOptions,
  asRows,
  storedSetLines,
  useChannelPresetData,
  usePrivateChannelMembers,
  useSaveChannel,
  voiceBitrateHelp,
  voiceBitrateOptions,
  type ChannelBase,
  type PresetBase,
} from '../../../../data/channelAdmin';
import {
  accessChanged,
  accessDraftFrom,
  draftSet,
  hidesFromActor,
  rebaseDraft,
  sameRows,
  type AccessDraft,
} from '../../../../data/channelAccessDraft';
import { splitView } from '@semaphore-chat/shared';
import { useCurrentUser } from '../../../../hooks/useCurrentUser';
import { useChannelPermissions } from '../../../../hooks/useChannelPermissions';
import type { Channel } from '../../../../types/channel.type';
import { OVERWRITES_MERGED_MESSAGE, OVERWRITES_NOTHING_LEFT_MESSAGE } from '../../../../utils/concurrentEdits';
import { getErrorMessage } from '../../../../utils/format';
import { getHttpStatus } from '../../../../utils/httpError';
import { logger } from '../../../../utils/logger';
import { AdaptiveDialog } from './AdaptiveDialog';
import { ChannelPermissionsPanel } from './ChannelPermissionsPanel';
import { ChannelWebhooksPanel } from './ChannelWebhooksPanel';

type EditTab = 'general' | 'permissions' | 'webhooks';

const NO_ROWS: NonNullable<PresetBase['rows']> = [];

export interface EditChannelDialogProps {
  channel: Channel;
  open: boolean;
  onClose(): void;
  /** `MANAGE_WEBHOOKS` in the community. */
  webhooks: boolean;
}

export function EditChannelDialog({ channel, open, onClose, webhooks }: EditChannelDialogProps): JSX.Element {
  const uid = useId();
  const tabsId = `${uid}-tabs`;
  const { caps, can } = useChannelPermissions(channel.communityId, channel.id);
  const managePermissions = caps?.managePermissions === true;
  const canView = () => can('view');
  const showWebhooks = webhooks && channel.type === 'TEXT';
  const [tab, setTab] = useState<EditTab>('general');
  const [base, setBase] = useState<ChannelBase>(() => ({
    name: channel.name,
    isPrivate: channel.isPrivate,
    slowmodeSeconds: channel.slowmodeSeconds,
    // An older server leaves the field out.
    voiceBitrateKbps: channel.voiceBitrateKbps ?? null,
  }));
  const [name, setName] = useState(channel.name);
  const [slowmode, setSlowmode] = useState(channel.slowmodeSeconds);
  const [bitrate, setBitrate] = useState(channel.voiceBitrateKbps ?? null);
  // Null while the switch is untouched: it shows the stored privacy
  const [privacy, setPrivacy] = useState<boolean | null>(null);
  const [presetBase, setPresetBase] = useState<PresetBase | null>(null);
  const [preset, setPreset] = useState<AccessDraft | null>(null);
  const [presetTouched, setPresetTouched] = useState(false);
  // The last save was refused because the stored set had moved.
  const [conflict, setConflict] = useState(false);
  const [tried, setTried] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  // A 409 from the PATCH belongs on the name field, not in the tab-wide alert.
  const [nameFailure, setNameFailure] = useState<string | null>(null);
  // The create's secret URL lives here so the Webhooks tab unmounting does not lose it.
  const [webhookSecret, setWebhookSecret] = useState<string | null>(null);
  const { save, saving } = useSaveChannel();
  const presetData = useChannelPresetData(channel.communityId, channel.id, { enabled: open && managePermissions });
  // The loaded preset is the draft's base, and an untouched draft follows a reload: what loads first may be an old
  // cached set (adjusted during render: no effect, StrictMode-safe).
  if (
    !presetTouched &&
    presetData.status === 'success' &&
    (presetBase === null ||
      presetBase.stored !== presetData.stored ||
      presetBase.revision !== presetData.revision ||
      presetBase.isPrivate !== presetData.isPrivate)
  ) {
    setPresetBase({ stored: presetData.stored, revision: presetData.revision, isPrivate: presetData.isPrivate, rows: asRows(presetData.overwrites) });
    setPreset(accessDraftFrom(presetData.stored, asRows(presetData.overwrites)));
  }

  const nameError = channelNameError(name);
  const { roles, actor } = presetData;
  const storedRows = presetBase?.rows ?? NO_ROWS;
  // A stored row for a role the list lacks: the role is newer than the list, so load it before permissions are saved
  const unknownRoles = storedRows
    .filter((row) => row.targetType === 'ROLE' && !roles.some((role) => role.id === row.roleId))
    .map((row) => row.roleId)
    .join();
  const { refetch } = presetData;
  useEffect(() => {
    if (unknownRoles !== '') refetch();
    // Once for each set of missing roles (not for a new `refetch`)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [unknownRoles]);
  // From the permissions once loaded; until then, or without the right to read them, as the editor opened
  const basePrivate = presetBase?.isPrivate ?? base.isPrivate;
  const isPrivate = privacy ?? basePrivate;
  const privacyChanged = managePermissions && isPrivate !== basePrivate;
  // The privacy is saved with the permissions
  const body = channelUpdateBody(
    name,
    base.name,
    channel.type === 'TEXT' ? slowmode : base.slowmodeSeconds,
    base.slowmodeSeconds,
    bitrate,
    base.voiceBitrateKbps,
  );
  const presetDirty =
    managePermissions && preset !== null && presetBase !== null && accessChanged(preset, presetBase.stored, storedRows, roles, actor);
  const permissionsDirty = presetDirty || privacyChanged;
  const dirty = body !== null || permissionsDirty;
  // Saving permissions now would leave the unknown role's row out; a rename alone is fine
  const roleLoading = unknownRoles !== '' && permissionsDirty;

  // The server refuses a save that would hide the channel from the person saving: say so instead.
  const { user } = useCurrentUser();
  const people = usePrivateChannelMembers(managePermissions && basePrivate ? channel.id : null);
  const drafted = preset !== null && presetBase !== null ? draftSet(preset, presetBase.stored, storedRows, roles, actor) : null;
  const privatizing = !basePrivate && isPrivate;
  const locksOut =
    drafted !== null &&
    canView() &&
    // Making it private cannot lock you out: the server adds you to its list
    !privatizing &&
    (isPrivate !== basePrivate || !sameRows(splitView(drafted.rows).view, splitView(storedRows).view)) &&
    hidesFromActor({
      rows: drafted.rows,
      isPrivate,
      actorRoleIds: actor.roleIds ?? [],
      // Until the list loads, leave it to the server
      onList: !people.query.data || people.members.some((person) => person.userId === user?.id),
      owner: actor.bestPosition === null,
    });

  // A long tab on a phone would leave the failure below the fold.
  const showFailure = useCallback((node: HTMLDivElement | null) => node?.scrollIntoView?.({ block: 'nearest' }), []);

  const confirmClose = useConfirmDestructive({
    title: 'Close the channel editor?',
    description: "You haven't copied the webhook URL. Close anyway?",
    confirmLabel: 'Close anyway',
    run: async () => onClose(),
  });
  const close = () => {
    if (saving) return;
    if (webhookSecret !== null) {
      confirmClose.request();
      return;
    }
    onClose();
  };
  const submit = async () => {
    setTried(true);
    setFailure(null);
    setNameFailure(null);
    setConflict(false);
    if (nameError !== null) {
      setTab('general');
      return;
    }
    if (roleLoading) return;
    const change =
      permissionsDirty && drafted !== null
        ? {
            preset: drafted.preset,
            overwrites: drafted.rows,
            ...(privacyChanged ? { isPrivate } : {}),
            ...(presetBase?.isPrivate === undefined ? {} : { expectedIsPrivate: presetBase.isPrivate }),
          }
        : null;
    try {
      await save(channel.id, { body, preset: change, expectedRevision: presetBase?.revision }, () =>
        // A retry of the other half starts from what is stored now
        setBase({
          name: name.trim(),
          isPrivate: basePrivate,
          slowmodeSeconds: channel.type === 'TEXT' ? slowmode : base.slowmodeSeconds,
          voiceBitrateKbps: bitrate,
        }),
      );
      onClose();
    } catch (cause) {
      logger.error('Failed to save the channel:', cause);
      if (cause instanceof ChannelSaveError && cause.step === 'channel' && channelNameTaken(cause.cause)) {
        setTab('general');
        setNameFailure(channelSaveMessage(cause.cause, 'save'));
      } else if (cause instanceof ChannelSaveError && cause.step === 'permissions' && getHttpStatus(cause.cause) === 409) {
        // The draft stays; the stored set and its revision move under it, so the next Save is a fresh decision.
        const latest = await presetData.reload();
        setTab('permissions');
        if (latest !== null) {
          // What this user changed, on top of theirs
          if (preset !== null && presetBase !== null) setPreset(rebaseDraft(preset, { ...presetBase, roles }, latest, actor));
          // The draft stays, so it no longer follows reloads.
          setPresetTouched(true);
          setPresetBase(latest);
          setConflict(true);
        } else {
          setFailure("Couldn't save the permissions. Try again.");
        }
      } else if (cause instanceof ChannelSaveError && cause.step === 'permissions') {
        // A role deleted meanwhile: once the roles reload, the next save leaves it out
        if (getHttpStatus(cause.cause) === 400) presetData.refetch();
        const failed = body !== null ? "The channel was saved, but its permissions weren't. Try again." : "Couldn't save the permissions. Try again.";
        // A refusal says what the server would not do
        setFailure(getHttpStatus(cause.cause) === 403 ? `${failed} ${getErrorMessage(cause.cause, '')}`.trim() : failed);
      } else {
        setFailure(channelSaveMessage(cause instanceof ChannelSaveError ? cause.cause : cause, 'save'));
      }
    }
  };

  const useTheirs = () => {
    if (presetBase === null) return;
    setPreset(accessDraftFrom(presetBase.stored, storedRows));
    setPrivacy(null);
    setPresetTouched(false);
    setConflict(false);
  };

  const tabs = [
    { id: 'general', label: 'General', panelId: `${uid}-panel` },
    ...(managePermissions ? [{ id: 'permissions', label: 'Permissions', panelId: `${uid}-panel` }] : []),
    ...(showWebhooks ? [{ id: 'webhooks', label: 'Webhooks', panelId: `${uid}-panel` }] : []),
  ];
  // A tab that went away (the permission was taken meanwhile) falls back to General.
  const shown: EditTab = tabs.some((entry) => entry.id === tab) ? tab : 'general';

  let panel: JSX.Element;
  if (shown === 'permissions') {
    panel = (
      <ChannelPermissionsPanel
        data={presetData}
        isPrivate={isPrivate}
        wasPrivate={basePrivate}
        storedRows={storedRows}
        canView={canView()}
        voice={channel.type === 'VOICE'}
        onPrivateChange={(value) => setPrivacy(value === basePrivate ? null : value)}
        draft={preset}
        onDraftChange={(next) => {
          setPresetTouched(true);
          setPreset(next);
        }}
        disabled={saving}
      />
    );
  } else if (shown === 'webhooks') {
    panel = <ChannelWebhooksPanel channelId={channel.id} secretUrl={webhookSecret} onSecretUrlChange={setWebhookSecret} />;
  } else {
    panel = (
      <Stack gap="lg">
        <TextField
          label="Channel name"
          value={name}
          onChange={(next) => {
            setName(next);
            setNameFailure(null);
          }}
          required
          maxLength={CHANNEL_NAME_MAX + 20}
          error={nameFailure ?? (tried ? (nameError ?? undefined) : undefined)}
          disabled={saving}
          onKeyDown={(event) => {
            if (event.key === 'Enter') {
              event.preventDefault();
              void submit();
            }
          }}
        />
        {channel.type === 'TEXT' && (
          <SelectField
            label="Slow mode"
            helper="How long members wait between messages."
            value={String(slowmode)}
            onChange={(next) => setSlowmode(Number(next))}
            options={slowmodeOptions(base.slowmodeSeconds, slowmode).map(({ seconds, label }) => ({ value: String(seconds), label }))}
            disabled={saving}
          />
        )}
        {channel.type === 'VOICE' && (
          <SelectField
            label="Bitrate"
            helper={voiceBitrateHelp(bitrate)}
            value={bitrate === null ? 'default' : String(bitrate)}
            onChange={(next) => setBitrate(next === 'default' ? null : Number(next))}
            options={[
              { value: 'default', label: 'Default' },
              ...voiceBitrateOptions(base.voiceBitrateKbps, bitrate).map((kbps) => ({ value: String(kbps), label: `${kbps} kbps` })),
            ]}
            disabled={saving}
          />
        )}
      </Stack>
    );
  }

  return (
    <>
      <AdaptiveDialog
        open={open}
        onClose={close}
        title={channel.type === 'TEXT' ? `Edit #${base.name}` : `Edit ${base.name}`}
        size="md"
        scroll="body"
        actions={
          <>
            <Button variant="ghost" onClick={close} disabled={saving}>
              Cancel
            </Button>
            <Button variant="primary" onClick={() => void submit()} loading={saving} disabled={!dirty || locksOut || roleLoading}>
              Save changes
            </Button>
          </>
        }
      >
        <Stack gap="lg">
          {tabs.length > 1 && <Tabs id={tabsId} label="Channel settings" tabs={tabs} value={shown} onChange={(id) => setTab(id as EditTab)} />}
          <div id={`${uid}-panel`} role={tabs.length > 1 ? 'tabpanel' : undefined} aria-labelledby={tabs.length > 1 ? tabElementId(tabsId, shown) : undefined}>
            {panel}
          </div>
          {locksOut && (
            <Alert severity="danger">
              You wouldn&apos;t be able to see this channel any more. Keep a role of yours allowed to view it.
            </Alert>
          )}
          {roleLoading && (
            <div ref={showFailure}>
              <Alert severity="danger" action={{ label: 'Try again', onClick: presetData.refetch }}>
                A new role is still loading.
              </Alert>
            </div>
          )}
          {failure !== null && (
            <div ref={showFailure}>
              <Alert severity="danger">{failure}</Alert>
            </div>
          )}
          {conflict && (
            <div ref={showFailure}>
              <Alert severity="danger" action={{ label: 'Use theirs', onClick: useTheirs }}>
                <Stack gap="xs">
                  <Text as="p">{dirty ? OVERWRITES_MERGED_MESSAGE : OVERWRITES_NOTHING_LEFT_MESSAGE}</Text>
                  <Text variant="section" as="p">
                    Now saved:
                  </Text>
                  {storedSetLines(presetData.overwrites, presetData.roles).map((line, index) => (
                    <Text key={`${index}-${line}`} as="p">
                      <span style={{ overflowWrap: 'anywhere' }}>{line}</span>
                    </Text>
                  ))}
                </Stack>
              </Alert>
            </div>
          )}
        </Stack>
      </AdaptiveDialog>
      {confirmClose.dialog}
    </>
  );
}
