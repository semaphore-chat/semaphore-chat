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
  buildDraft,
  channelNameError,
  channelNameTaken,
  channelSaveMessage,
  channelUpdateBody,
  presetChanged,
  presetDraftFrom,
  storedSetLines,
  useChannelPresetData,
  useSaveChannel,
  type ChannelBase,
  type PresetBase,
  type PresetDraft,
} from '../../../../data/channelAdmin';
import { useChannelPermissions } from '../../../../hooks/useChannelPermissions';
import type { Channel } from '../../../../types/channel.type';
import { OVERWRITES_CHANGED_MESSAGE } from '../../../../utils/concurrentEdits';
import { getHttpStatus } from '../../../../utils/httpError';
import { logger } from '../../../../utils/logger';
import { AdaptiveDialog } from './AdaptiveDialog';
import { ChannelPermissionsPanel } from './ChannelPermissionsPanel';
import { ChannelWebhooksPanel } from './ChannelWebhooksPanel';

type EditTab = 'general' | 'permissions' | 'webhooks';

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
  const { caps } = useChannelPermissions(channel.communityId, channel.id);
  const managePermissions = caps?.managePermissions === true;
  const showWebhooks = webhooks && channel.type === 'TEXT';
  const [tab, setTab] = useState<EditTab>('general');
  const [base, setBase] = useState<ChannelBase>(() => ({ name: channel.name, isPrivate: channel.isPrivate }));
  const [name, setName] = useState(channel.name);
  const [isPrivate, setIsPrivate] = useState(channel.isPrivate);
  const [presetBase, setPresetBase] = useState<PresetBase | null>(null);
  const [preset, setPreset] = useState<PresetDraft | null>(null);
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
    setPresetBase({ stored: presetData.stored, revision: presetData.revision });
    setPreset(presetDraftFrom(presetData.stored));
  }

  const nameError = channelNameError(name);
  const body = channelUpdateBody({ name, isPrivate: managePermissions ? isPrivate : base.isPrivate }, base);
  const presetDirty = managePermissions && preset !== null && presetBase !== null && presetChanged(preset, presetBase.stored);
  const dirty = body !== null || presetDirty;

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
    const built = presetDirty && preset !== null ? buildDraft(preset, presetData.roles, presetData.actor) : null;
    try {
      await save(channel.id, { body, preset: built, expectedRevision: presetBase?.revision }, () => setBase({ name: name.trim(), isPrivate: managePermissions ? isPrivate : base.isPrivate }));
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
          // The draft stays, so it no longer follows reloads.
          setPresetTouched(true);
          setPresetBase(latest);
          setConflict(true);
        } else {
          setFailure("Couldn't save the permissions. Try again.");
        }
      } else if (cause instanceof ChannelSaveError && cause.step === 'permissions') {
        setFailure(body !== null ? "The channel was saved, but its permissions weren't. Try again." : "Couldn't save the permissions. Try again.");
      } else {
        setFailure(channelSaveMessage(cause instanceof ChannelSaveError ? cause.cause : cause, 'save'));
      }
    }
  };

  const useTheirs = () => {
    if (presetBase === null) return;
    setPreset(presetDraftFrom(presetBase.stored));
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
            <Button variant="primary" onClick={() => void submit()} loading={saving} disabled={!dirty}>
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
