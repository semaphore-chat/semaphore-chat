/**
 * The voice user menu on the Lounge's stage and on the people listed under a voice room: the header (picture and name),
 * "Mute for me", "User volume", "Stream volume" when they share audio, "View
 * profile", and "Server mute"/"Server unmute" and "Remove from call" (which asks first) for a moderator. Yours has only
 * "View profile". A moderator gets Kick, Time out (or Remove timeout) and Ban after the server
 * mute (`moderationEntries`, the native client's order); server mute and "Remove from call" are only for your own
 * call. Kick removes them from the community; "Remove from call" only from the call.
 *
 * `RoomUserMenuView` is the arrangement (stories and tests feed it a model);
 * `RoomUserMenu` reads the person's volume (`useParticipantVolume`) and the
 * server-side half (`useVoiceUserMenu`) and opens in `RoomOverlay`: a Popover
 * at the row button or the right-click point, a Sheet on a phone or a
 * touch-first layout.
 *
 * The kit Menu cannot hold a slider, so this is a Popover, not a Menu.
 */
import { useState, type JSX } from 'react';
import {
  Avatar,
  Checkbox,
  Icon,
  IconButton,
  ListRow,
  Popover,
  Slider,
  Stack,
  Text,
  useConfirmDestructive,
} from '../../../../kit';
import { useParticipantVolume, type ParticipantVolume } from '../../../../data/participantVolume';
import { useSoundboardMute } from '../../../../data/soundboard';
import { useVoiceUserMenu } from '../../../../data/voiceUserMenu';
import { useMemberModeration } from '../../../../data/memberModeration';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { useCurrentUser } from '../../../../hooks/useCurrentUser';
import { serverErrorMessage } from '../../../../utils/serverErrorMessage';
import { RoomOverlay } from './RoomOverlay';
import { moderationEntries, type ModerationEntry } from '../../pieces/moderation/moderationEntries';
import { useModerationRequest } from '../../pieces/moderation/moderationRequest';

export interface RoomUserMenuViewProps {
  name: string;
  avatarSrc?: string;
  /** This is you: only "View profile". */
  isLocal: boolean;
  deafened?: boolean;
  serverMuted: boolean;
  canServerMute: boolean;
  /** The last server mute/unmute failed: says so under the server action. */
  serverMuteFailed?: boolean;
  /** "Remove from call": a moderator, in your own call. */
  canRemove?: boolean;
  onRemove?(): void;
  /** "Mute soundboard" for this person; absent for yourself and in a DM. */
  soundboard?: { muted: boolean; toggle(): void };
  /** Your volume for their mic; absent for yourself. */
  volume?: Pick<ParticipantVolume, 'percent' | 'muted' | 'setPercent' | 'toggleMuted'>;
  /** Your volume for their share's audio; absent unless they share with audio. */
  stream?: Pick<ParticipantVolume, 'percent' | 'muted' | 'setPercent' | 'toggleMuted'>;
  /** Kick, Time out and Ban, as this user may (`moderationEntries`). */
  moderation?: readonly ModerationEntry[];
  onViewProfile(): void;
  onToggleServerMute(): void;
}

const PANEL = { minWidth: '16rem', maxWidth: '100%', boxSizing: 'border-box' } as const;

export function RoomUserMenuView({
  name,
  avatarSrc,
  isLocal,
  deafened = false,
  serverMuted,
  canServerMute,
  serverMuteFailed = false,
  canRemove = false,
  onRemove,
  soundboard,
  volume,
  stream,
  onViewProfile,
  moderation = [],
  onToggleServerMute,
}: RoomUserMenuViewProps): JSX.Element {
  return (
    <div style={PANEL}>
      <Stack gap="md">
        <Stack direction="row" gap="sm" fill>
          <Avatar name={name} src={avatarSrc} size="md" decorative />
          <Stack gap="xs" fill align="start">
            <Text variant="bodyStrong" truncate>
              {name}
            </Text>
            {(deafened || serverMuted) && (
              <Stack direction="row" gap="xs">
                {deafened && <Icon name="HeadphoneOff" size="sm" tone="secondary" label="Deafened" />}
                {serverMuted && <Icon name="MicOff" size="sm" tone="secondary" label="Server muted" />}
              </Stack>
            )}
          </Stack>
        </Stack>

        {!isLocal && volume && (
          <>
            <Checkbox checked={volume.muted} onChange={() => volume.toggleMuted()} label="Mute for me" />
            <Slider
              label="User volume"
              value={volume.percent}
              min={0}
              max={200}
              onChange={volume.setPercent}
              formatValue={(value) => `${value}%`}
            />
            {soundboard && (
              <Checkbox checked={soundboard.muted} onChange={() => soundboard.toggle()} label="Mute soundboard" />
            )}
            {stream && (
              <Slider
                label="Stream volume"
                value={stream.percent}
                min={0}
                max={200}
                onChange={stream.setPercent}
                formatValue={(value) => `${value}%`}
              />
            )}
          </>
        )}

        <Stack gap="xs">
          <ListRow primary="View profile" leading={<Icon name="User" />} onClick={onViewProfile} />
          {!isLocal && canServerMute && (
            <>
              <ListRow
                primary={serverMuted ? 'Server unmute' : 'Server mute'}
                leading={<Icon name={serverMuted ? 'Mic' : 'MicOff'} />}
                onClick={onToggleServerMute}
              />
              {serverMuteFailed && (
                <div role="alert">
                  <Text variant="meta" tone="danger">
                    Couldn't mute {name}
                  </Text>
                </div>
              )}
            </>
          )}
          {!isLocal && canRemove && (
            <ListRow primary="Remove from call" leading={<Icon name="PhoneOff" />} onClick={onRemove} />
          )}
          {!isLocal &&
            moderation.map((entry) => (
              <ListRow
                key={entry.id}
                primary={entry.label}
                leading={entry.icon ? <Icon name={entry.icon} tone={entry.tone === 'danger' ? 'danger' : undefined} /> : undefined}
                disabled={entry.disabled}
                onClick={entry.onSelect}
              />
            ))}
        </Stack>
      </Stack>
    </div>
  );
}

export interface RoomUserMenuProps {
  open: boolean;
  identity: string;
  name: string;
  avatarFileId: string | null;
  communityId: string | null;
  /** You are in this room's call (the server mute acts on your call). Default: true. */
  inYourCall?: boolean;
  deafened?: boolean;
  /** The row button, or the tile the right-click opened on; focus returns here. */
  anchor: HTMLElement | null;
  /** Open at this viewport point instead of beside `anchor` (a right-click at the cursor). */
  point?: { x: number; y: number };
  onClose(): void;
}

interface UserMenuProps extends RoomUserMenuProps {
  /** The row is your own account (a room you are not in has no local participant to say so). */
  isYou?: boolean;
  moderation?: readonly ModerationEntry[];
}

export function RoomUserMenu(props: RoomUserMenuProps): JSX.Element {
  const moderate = useModerationRequest();
  return moderate === null ? <UserMenu {...props} /> : <ModeratedUserMenu {...props} moderate={moderate} />;
}

/** The menu where a moderation host is mounted: it asks what you may do to this person. */
function ModeratedUserMenu({
  moderate,
  ...props
}: RoomUserMenuProps & { moderate: NonNullable<ReturnType<typeof useModerationRequest>> }): JSX.Element {
  const { identity, name, communityId, open } = props;
  const { user: me } = useCurrentUser();
  const moderation = useMemberModeration(communityId, identity, open);
  const entries = moderationEntries(moderation, (kind) => {
    if (communityId !== null) moderate({ kind, communityId, userId: identity, name });
  });
  return <UserMenu {...props} isYou={me?.id === identity} moderation={entries} />;
}

function UserMenu({
  open,
  identity,
  name,
  avatarFileId,
  communityId,
  inYourCall = true,
  deafened = false,
  anchor,
  point,
  onClose,
  isYou = false,
  moderation = [],
}: UserMenuProps): JSX.Element {
  const { blobUrl } = useAuthenticatedImage(avatarFileId);
  const volume = useParticipantVolume(identity, 'voice');
  const stream = useParticipantVolume(identity, 'share');
  const user = useVoiceUserMenu(identity, communityId);
  const soundboard = useSoundboardMute(identity);
  const isLocal = user.isLocal || isYou;
  const canRemove = inYourCall && user.canServerMute;
  const remove = useConfirmDestructive({
    title: `Remove ${name} from the call?`,
    description: 'They can join again.',
    confirmLabel: 'Remove',
    run: () => user.removeFromCall(),
    errorMessage: (error) => serverErrorMessage(error, `Couldn't remove ${name} from the call.`),
    onDone: onClose,
  });
  // A confirm not yet answered goes when the right does (a role or rank change).
  const showsConfirm = canRemove || remove.phase === 'working' || remove.phase === 'failed';
  return (
    <>
    <RoomOverlay open={open} anchor={anchor} point={point} title={`Options for ${name}`} onClose={onClose}>
      <RoomUserMenuView
        name={name}
        avatarSrc={blobUrl ?? undefined}
        isLocal={isLocal}
        deafened={deafened}
        serverMuted={inYourCall && user.serverMuted}
        canServerMute={inYourCall && user.canServerMute}
        serverMuteFailed={user.muteFailed}
        canRemove={canRemove}
        onRemove={remove.request}
        volume={isLocal ? undefined : volume}
        stream={!isLocal && stream.hasTrack ? stream : undefined}
        soundboard={isLocal || communityId === null ? undefined : soundboard}
        moderation={moderation.map((entry) => ({
          ...entry,
          onSelect: () => {
            onClose();
            entry.onSelect();
          },
        }))}
        onViewProfile={() => {
          onClose();
          user.openProfile();
        }}
        onToggleServerMute={() => {
          // Close only when it worked: a failure stays here to say so.
          void user.toggleServerMute().then((ok) => {
            if (ok) onClose();
          });
        }}
      />
    </RoomOverlay>
    {showsConfirm && remove.dialog}
    </>
  );
}

export interface RoomShareVolumeViewProps {
  percent: number;
  muted: boolean;
  onSetPercent(percent: number): void;
  onToggleMuted(): void;
}

/** The small panel behind a focused share's Volume button: mute and the stream's volume. */
export function RoomShareVolumeView({
  percent,
  muted,
  onSetPercent,
  onToggleMuted,
}: RoomShareVolumeViewProps): JSX.Element {
  return (
    <div style={PANEL}>
      <Stack gap="sm">
        <Checkbox checked={muted} onChange={() => onToggleMuted()} label="Mute for me" />
        <Slider
          label="Stream volume"
          value={percent}
          min={0}
          max={200}
          onChange={onSetPercent}
          formatValue={(value) => `${value}%`}
        />
      </Stack>
    </div>
  );
}

/** The focused remote share's Volume button (only when its share has audio) and its popover. */
export function RoomShareVolumeButton({ identity, name }: { identity: string; name: string }): JSX.Element | null {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const stream = useParticipantVolume(identity, 'share');
  if (!stream.hasTrack) return null;
  const label = `Stream volume for ${name}`;
  return (
    <>
      {/* A muted share keeps its mark on the tile (MediaTile's `data-kit-keep`). */}
      <span data-kit-keep={stream.muted || undefined} style={{ display: 'contents' }}>
        <IconButton
          icon={stream.muted ? 'VolumeX' : 'Volume2'}
          label={label}
          size="sm"
          variant="soft"
          aria-haspopup="dialog"
          aria-expanded={anchor !== null}
          onClick={(event) => setAnchor(event.currentTarget)}
        />
      </span>
      <Popover open={anchor !== null} anchor={anchor} onClose={() => setAnchor(null)} label={label} placement="top-end">
        <RoomShareVolumeView
          percent={stream.percent}
          muted={stream.muted}
          onSetPercent={stream.setPercent}
          onToggleMuted={stream.toggleMuted}
        />
      </Popover>
    </>
  );
}
