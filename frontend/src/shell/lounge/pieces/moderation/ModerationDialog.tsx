/**
 * Ban, kick, time out and remove a timeout, each asked first: the native client's dialogs (`moderation/dialogs.rs`),
 * which are classic's. Each has an optional reason (soft cap 512 characters, as native); a ban is permanent or for a
 * length, a timeout for a length. A refusal is shown in the server's words and the dialog stays.
 *
 * `ModerationDialogView` is the arrangement (stories and tests); the default export sends it.
 */
import { useEffect, useState, type JSX } from 'react';
import { Alert, Button, Dialog, RadioGroup, Stack, Text, TextField, useToasts } from '../../../../kit';
import { useCommunity } from '../../../../data/communities';
import { useMemberAdmin } from '../../../../data/communityPeople';
import {
  BAN_DURATIONS,
  DEFAULT_BAN_SECONDS,
  DEFAULT_TIMEOUT_SECONDS,
  TIMEOUT_DURATIONS,
  type DurationOption,
} from '../../../../utils/moderationDurations';
import { getErrorMessage } from '../../../../utils/format';
import { logger } from '../../../../utils/logger';
import type { ModerationKind, ModerationRequest } from './moderationRequest';

export const REASON_MAX = 512;

const WORDS: Record<ModerationKind, { title: (name: string) => string; confirm: string; done: (name: string) => string }> = {
  ban: { title: (name) => `Ban ${name}`, confirm: 'Ban user', done: (name) => `Banned ${name}` },
  kick: { title: (name) => `Kick ${name}`, confirm: 'Kick user', done: (name) => `Kicked ${name}` },
  timeout: { title: (name) => `Time out ${name}`, confirm: 'Time out user', done: (name) => `Timed out ${name}` },
  'remove-timeout': {
    title: (name) => `Remove timeout for ${name}`,
    confirm: 'Remove timeout',
    done: (name) => `Removed ${name}'s timeout`,
  },
};

function description(kind: ModerationKind, permanent: boolean, community: string): string {
  switch (kind) {
    case 'ban':
      return `This user will be removed from ${community} and prevented from rejoining${permanent ? '' : ' until the ban expires'}.`;
    case 'kick':
      return `This user will be removed from ${community} but can rejoin if they have an invite link.`;
    case 'timeout':
      return `This user will be unable to send messages in ${community} for the selected duration.`;
    case 'remove-timeout':
      return 'Are you sure you want to remove this timeout? The user will be able to send messages immediately.';
  }
}

export interface ModerationValues {
  reason?: string;
  /** A ban that does not end. */
  permanent: boolean;
  /** The length of a temporary ban, or of a timeout. */
  seconds: number;
}

export interface ModerationDialogViewProps {
  open: boolean;
  kind: ModerationKind;
  name: string;
  /** The community's name, once known. */
  community?: string;
  busy: boolean;
  /** The server's refusal. */
  error: string | null;
  onConfirm(values: ModerationValues): void;
  onClose(): void;
}

function Lengths({
  options,
  seconds,
  onChange,
  disabled,
}: {
  options: readonly DurationOption[];
  seconds: number;
  onChange(seconds: number): void;
  disabled: boolean;
}): JSX.Element {
  // The end if confirmed now: the dialog re-renders as that minute moves on.
  const [, setMinute] = useState(0);
  useEffect(() => {
    const timer = setInterval(() => setMinute(Math.floor((Date.now() + seconds * 1000) / 60_000)), 1000);
    return () => clearInterval(timer);
  }, [seconds]);
  const until = new Date(Date.now() + seconds * 1000).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
  return (
    <Stack gap="xs">
      <RadioGroup
        label="Duration"
        orientation="horizontal"
        value={String(seconds)}
        onChange={(value) => onChange(Number(value))}
        options={options.map((option) => ({ value: String(option.value), label: option.label }))}
        disabled={disabled}
      />
      <Text variant="meta" tone="secondary">
        Until {until}
      </Text>
    </Stack>
  );
}

export function ModerationDialogView({ open, kind, name, community = 'this community', busy, error, onConfirm, onClose }: ModerationDialogViewProps): JSX.Element {
  const [reason, setReason] = useState('');
  const [permanent, setPermanent] = useState(true);
  const [banSeconds, setBanSeconds] = useState(DEFAULT_BAN_SECONDS);
  const [timeoutSeconds, setTimeoutSeconds] = useState(DEFAULT_TIMEOUT_SECONDS);
  const length = [...reason.trim()].length;
  const tooLong = length > REASON_MAX;
  const words = WORDS[kind];
  const close = () => {
    if (!busy) onClose();
  };
  const confirm = () =>
    onConfirm({ reason: reason.trim() || undefined, permanent, seconds: kind === 'ban' ? banSeconds : timeoutSeconds });

  return (
    <Dialog
      open={open}
      onClose={close}
      size="md"
      title={words.title(name)}
      description={description(kind, permanent, community)}
      actions={
        <>
          <Button variant="ghost" aria-disabled={busy} onClick={close}>
            Cancel
          </Button>
          <Button variant={kind === 'remove-timeout' ? 'primary' : 'danger'} loading={busy} disabled={tooLong} onClick={confirm}>
            {words.confirm}
          </Button>
        </>
      }
    >
      <Stack gap="md">
        {error !== null && <Alert severity="danger">{error}</Alert>}
        <TextField
          label="Reason (optional)"
          multiline
          rows={2}
          placeholder="Shown in the moderation log"
          value={reason}
          onChange={setReason}
          helper={`${length}/${REASON_MAX}`}
          error={tooLong ? `Keep the reason to ${REASON_MAX} characters · ${length}/${REASON_MAX}` : undefined}
          disabled={busy}
        />
        {kind === 'ban' && (
          <RadioGroup
            label="Ban duration"
            orientation="horizontal"
            value={permanent ? 'permanent' : 'temporary'}
            onChange={(value) => setPermanent(value === 'permanent')}
            options={[
              { value: 'temporary', label: 'Temporary' },
              { value: 'permanent', label: 'Permanent' },
            ]}
            disabled={busy}
          />
        )}
        {kind === 'ban' && !permanent && <Lengths options={BAN_DURATIONS} seconds={banSeconds} onChange={setBanSeconds} disabled={busy} />}
        {kind === 'timeout' && <Lengths options={TIMEOUT_DURATIONS} seconds={timeoutSeconds} onChange={setTimeoutSeconds} disabled={busy} />}
      </Stack>
    </Dialog>
  );
}

export interface ModerationDialogProps {
  open: boolean;
  request: ModerationRequest;
  onClose(): void;
}

export default function ModerationDialog({ open, request, onClose }: ModerationDialogProps): JSX.Element {
  const { kind, communityId, userId, name } = request;
  const admin = useMemberAdmin(communityId);
  const { community } = useCommunity(communityId);
  const toasts = useToasts();
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const send = async ({ reason, permanent, seconds }: ModerationValues) => {
    setError(null);
    setBusy(true);
    try {
      if (kind === 'kick') await admin.kick(userId, { reason });
      else if (kind === 'ban') {
        const expiresAt = permanent ? undefined : new Date(Date.now() + seconds * 1000).toISOString();
        await admin.ban(userId, { reason, expiresAt });
      } else if (kind === 'timeout') await admin.timeout(userId, { durationSeconds: seconds, reason });
      else await admin.removeTimeout(userId, { reason });
      toasts.show({ id: 'member-moderated', tone: 'positive', message: WORDS[kind].done(name) });
      onClose();
    } catch (failure) {
      logger.error('Failed to moderate a member:', failure);
      setError(getErrorMessage(failure, "Couldn't finish that. Try again."));
    } finally {
      setBusy(false);
    }
  };

  return (
    <ModerationDialogView
      open={open}
      kind={kind}
      name={name}
      community={community?.name}
      busy={busy}
      error={error}
      onConfirm={(values) => void send(values)}
      onClose={onClose}
    />
  );
}
