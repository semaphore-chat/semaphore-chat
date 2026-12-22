/**
 * The channel editor (#848 C4 U3a part 2), from the Channels section's Edit and the channel list's gear: General (the
 * name), Permissions (Private and the presets, for someone the server lets manage this channel's permissions:
 * `caps.managePermissions`) and Webhooks (a text channel, with `MANAGE_WEBHOOKS`). Save sends what changed in General
 * and Permissions, as the classic dialog's Save; Webhooks act at once. A bottom sheet on a phone.
 *
 * The draft starts from the channel as it was when the editor opened (and the preset as it loads, following reloads
 * until the user edits it), and only what differs from that is sent: a rename or preset change someone else makes meanwhile is not undone by fields this
 * user did not touch. Mount it with a fresh `key` each time it opens (`useChannelEditor`).
 */
import { useCallback, useId, useState, type JSX } from 'react';
import { Alert, Button, Stack, Tabs, Text, TextField, tabElementId, useConfirmDestructive } from '../../../../kit';
import {
  CHANNEL_NAME_MAX,
  ChannelSaveError,
  channelNameError,
  channelNameTaken,
  channelSaveMessage,
  channelUpdateBody,
  asRows,
  storedSetLines,
  useChannelPresetData,
  usePrivateChannelMembers,
  useSaveChannel,
  type ChannelBase,
  type PresetBase,
} from '../../../../data/channelAdmin';
import {
  VIEW,
  accessChanged,
  accessDraftFrom,
  draftSet,
  hidesFromActor,
  sameRows,
  type AccessDraft,
} from '../../../../data/channelAccessDraft';
import { detectPreset, splitView } from '@semaphore-chat/shared';
import { useCurrentUser } from '../../../../hooks/useCurrentUser';
import { useChannelPermissions } from '../../../../hooks/useChannelPermissions';
import type { Channel } from '../../../../types/channel.type';
import { OVERWRITES_CHANGED_MESSAGE } from '../../../../utils/concurrentEdits';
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
  const [base, setBase] = useState<ChannelBase>(() => ({ name: channel.name, isPrivate: channel.isPrivate }));
  const [name, setName] = useState(channel.name);
  const [isPrivate, setIsPrivate] = useState(channel.isPrivate);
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
    (presetBase === null || presetBase.stored !== presetData.stored || presetBase.revision !== presetData.revision)
  ) {
    setPresetBase({ stored: presetData.stored, revision: presetData.revision, rows: asRows(presetData.overwrites) });
    setPreset(accessDraftFrom(presetData.stored, asRows(presetData.overwrites)));
  }

  const nameError = channelNameError(name);
  const body = channelUpdateBody({ name, isPrivate: managePermissions ? isPrivate : base.isPrivate }, base);
  const { roles, actor } = presetData;
  const viewSupported = presetData.overridableActions?.includes(VIEW) === true;
  const storedRows = presetBase?.rows ?? NO_ROWS;
  const presetDirty =
    managePermissions && preset !== null && presetBase !== null && accessChanged(preset, presetBase.stored, storedRows, roles, actor);
  const dirty = body !== null || presetDirty;

  // The server refuses a save that would hide the channel from the person saving: say so instead.
  const { user } = useCurrentUser();
  const people = usePrivateChannelMembers(managePermissions && viewSupported && base.isPrivate ? channel.id : null);
  const drafted = preset !== null && presetBase !== null ? draftSet(preset, presetBase.stored, storedRows, roles, actor) : null;
  const privatizing = !base.isPrivate && isPrivate;
  const locksOut =
    viewSupported &&
    drafted !== null &&
    canView() &&
    (privatizing || isPrivate !== base.isPrivate || !sameRows(splitView(drafted.rows).view, splitView(storedRows).view)) &&
    hidesFromActor({
      rows: drafted.rows,
      // Made private: the permissions are written while it is still public, and the server then adds you to it
      isPrivate: privatizing ? false : isPrivate,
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
  const permissionsFirst = () => viewSupported && privatizing;

  const submit = async () => {
    setTried(true);
    setFailure(null);
    setNameFailure(null);
    setConflict(false);
    if (nameError !== null) {
      setTab('general');
      return;
    }
    const change =
      presetDirty && drafted !== null ? { preset: drafted.preset, overwrites: drafted.rows, includesView: viewSupported } : null;
    let permissionsSaved = false;
    try {
      await save(
        channel.id,
        { body, preset: change, expectedRevision: presetBase?.revision },
        () => setBase({ name: name.trim(), isPrivate: managePermissions ? isPrivate : base.isPrivate }),
        (saved) => {
          // A retry of the other half starts from what is stored now
          permissionsSaved = true;
          const rows = asRows(saved.overwrites);
          const stored = detectPreset(rows);
          setPresetTouched(true);
          setPresetBase({ stored, revision: saved.revision, rows });
          setPreset(accessDraftFrom(stored, rows));
        },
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
          // Who can see it follows theirs, unless this user changed it
          if (preset !== null && !preset.rows && sameRows(preset.view, splitView(storedRows).view)) {
            setPreset({ ...preset, view: splitView(latest.rows ?? NO_ROWS).view });
          }
          // The draft stays, so it no longer follows reloads.
          setPresetTouched(true);
          setPresetBase(latest);
          setConflict(true);
        } else {
          setFailure("Couldn't save the permissions. Try again.");
        }
      } else if (cause instanceof ChannelSaveError && cause.step === 'permissions') {
        const failed = body !== null && !permissionsFirst() ? "The channel was saved, but its permissions weren't. Try again." : "Couldn't save the permissions. Try again.";
        // A refusal says what the server would not do
        setFailure(getHttpStatus(cause.cause) === 403 ? `${failed} ${getErrorMessage(cause.cause, '')}`.trim() : failed);
      } else {
        const message = channelSaveMessage(cause instanceof ChannelSaveError ? cause.cause : cause, 'save');
        setFailure(permissionsSaved ? `The permissions were saved, but the channel wasn't made private. ${message}` : message);
      }
    }
  };

  const useTheirs = () => {
    if (presetBase === null) return;
    setPreset(accessDraftFrom(presetBase.stored, storedRows));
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
        wasPrivate={base.isPrivate}
        storedRows={storedRows}
        canView={canView()}
        voice={channel.type === 'VOICE'}
        onPrivateChange={setIsPrivate}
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
    );
  }

  return (
    <>
      <AdaptiveDialog
        open={open}
        onClose={close}
        title={channel.type === 'TEXT' ? `Edit #${base.name}` : `Edit ${base.name}`}
        size="md"
        actions={
          <>
            <Button variant="ghost" onClick={close} disabled={saving}>
              Cancel
            </Button>
            <Button variant="primary" onClick={() => void submit()} loading={saving} disabled={!dirty || locksOut}>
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
          {failure !== null && (
            <div ref={showFailure}>
              <Alert severity="danger">{failure}</Alert>
            </div>
          )}
          {conflict && (
            <div ref={showFailure}>
              <Alert severity="danger" action={{ label: 'Use theirs', onClick: useTheirs }}>
                <Stack gap="xs">
                  <Text as="p">{OVERWRITES_CHANGED_MESSAGE}</Text>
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
