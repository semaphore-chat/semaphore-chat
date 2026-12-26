/**
 * One tile of the voice room's stage (`StageTile`, from `data/voiceStage`):
 *
 * - a watched remote video or one of your own tracks is a `VideoTile` (your own camera mirrored);
 * - a share or camera that is published but not watched is offered, with a "Watch" action that watches it and, for a
 *   share on a phone, puts it on stage (nothing is received until someone presses it);
 * - a tile given `onPress` is pressable ("Show <name> on stage"); the focused remote one has "Stop watching" in its
 *   top-right corner and a share's volume bottom right, both shown on hover and focus (always on touch, and the
 *   volume while muted);
 * - someone else's watched screen says what is arriving ("1080p 60");
 * - a person with no video is an avatar tile. Deafened and server-muted are marks on every kind;
 * - a DM member who is not in the call is an absent tile: greyed, "Calling…" (pulsing) while the call rings them and
 *   "Not in the call" otherwise. It has no menu, no Watch and no actions.
 */
import type { JSX } from 'react';
import { Button, IconButton, MediaTile, Stack, type MediaTileStatus } from '../../../../kit';
import type { StageTile, VoiceStage } from '../../../../data/voiceStage';
import { replayMarkLine } from '../../../../data/replayNotice';
import { useSoundBadge } from '../../../../data/soundboard';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { VideoTile } from '../../call/VideoTile';
import { RoomShareVolumeButton } from './RoomUserMenu';

export type RoomTileStage = Pick<VoiceStage, 'watch' | 'stopWatchingTile'>;

export function marksOf(person: { deafened: boolean; serverMuted: boolean }): MediaTileStatus[] {
  return [...(person.deafened ? (['deafened'] as const) : []), ...(person.serverMuted ? (['muted'] as const) : [])];
}

/** A person with no video: their picture (or initials), name and marks. */
export function AvatarPersonTile({
  name,
  avatarFileId,
  speaking = false,
  deafened = false,
  serverMuted = false,
  replayNote,
  onOpenActions,
  absent,
  sound,
}: {
  name: string;
  avatarFileId: string | null;
  speaking?: boolean;
  deafened?: boolean;
  serverMuted?: boolean;
  /** Their replay includes voices: the mark's sentence. */
  replayNote?: string;
  onOpenActions?: (at: { x: number; y: number }) => void;
  /** Not in the call: greyed, with this note under the name. */
  absent?: { note: string; pulse?: boolean };
  /** The soundboard sound they are playing. */
  sound?: { emoji: string | null; name: string };
}): JSX.Element {
  const { blobUrl } = useAuthenticatedImage(avatarFileId);
  return (
    <MediaTile
      kind="avatar"
      label={name}
      speaking={speaking}
      avatarSrc={blobUrl ?? undefined}
      status={marksOf({ deafened, serverMuted })}
      replayNote={replayNote}
      onOpenActions={onOpenActions}
      absent={absent}
      sound={sound}
    />
  );
}

export function RoomTile({
  tile,
  stage,
  focused = false,
  onOpenActions,
  onPress,
  pressLabel = `Show ${tile.name} on stage`,
  onWatched,
  onStopped,
}: {
  tile: StageTile;
  stage: RoomTileStage;
  /** This is the tile on stage (with "Stop watching"), not one of the strip or grid. */
  focused?: boolean;
  /** A right-click (or the menu key) on the tile: open the person's menu at that point. */
  onOpenActions?: (at: { x: number; y: number }) => void;
  /** Makes a video tile a button (not the focused remote one, whose button is its action). */
  onPress?: () => void;
  pressLabel?: string;
  /** Its Watch was pressed. */
  onWatched?: () => void;
  /** Its Stop watching was pressed. */
  onStopped?: () => void;
}): JSX.Element {
  const { watch, stopWatchingTile } = stage;
  const status = marksOf(tile);
  const replayNote = replayMarkLine({ id: tile.identity, name: tile.name, recordsVoices: tile.recordsVoices }, tile.isLocal ? tile.identity : null);
  // On the person's camera or avatar tile, not their shared screen.
  const sound = useSoundBadge(tile.kind === 'camera' || tile.kind === 'avatar' ? tile.identity : '');

  // A DM member who is not in the call: nobody to act on, so no menu, no Watch and no actions.
  if (tile.kind === 'absent') {
    return (
      <AvatarPersonTile
        name={tile.name}
        avatarFileId={tile.avatarFileId}
        absent={tile.ringing ? { note: 'Calling…', pulse: true } : { note: 'Not in the call' }}
      />
    );
  }

  if (tile.kind === 'avatar') {
    const person = (
      <AvatarPersonTile
        name={tile.name}
        avatarFileId={tile.avatarFileId}
        speaking={tile.speaking}
        deafened={tile.deafened}
        serverMuted={tile.serverMuted}
        replayNote={replayNote}
        onOpenActions={onOpenActions}
        sound={sound}
      />
    );
    // A camera published but not watched: the kit draws no action on an avatar tile (and no avatar on a camera
    // tile without a video), so the Watch button sits under it, as its own button rather than inside the tile.
    if (!tile.offered) return person;
    return (
      <Stack gap="xs">
        {person}
        <Button
          variant="soft"
          size="sm"
          aria-label={`Watch ${tile.name}'s camera`}
          onClick={() => {
            watch({ identity: tile.identity, kind: 'camera' });
            onWatched?.();
          }}
        >
          Watch
        </Button>
      </Stack>
    );
  }

  const what = tile.kind === 'screen' ? 'screen' : 'camera';
  if (tile.offered) {
    return (
      <MediaTile
        kind={tile.kind}
        label={tile.kind === 'screen' ? `${tile.name}'s screen` : tile.name}
        speaking={tile.speaking}
        status={status}
        replayNote={replayNote}
        sound={sound}
        onOpenActions={onOpenActions}
        action={
          <Button
            variant="soft"
            size="sm"
            aria-label={`Watch ${tile.name}'s ${what}`}
            onClick={() => {
              watch({ identity: tile.identity, kind: tile.kind as 'screen' | 'camera' });
              onWatched?.();
            }}
          >
            Watch
          </Button>
        }
      />
    );
  }

  const video = {
    tile: { name: tile.name, kind: tile.kind, track: tile.track, speaking: tile.speaking },
    status,
    replayNote,
    sound,
    mirrored: tile.isLocal && tile.kind === 'camera',
    label: tile.isLocal && tile.kind === 'screen' ? 'Your screen' : undefined,
    onOpenActions,
    showQuality: tile.kind === 'screen' && !tile.isLocal,
    fullScreen: tile.kind === 'screen' && !tile.isLocal,
  };
  const pressable = onPress ? <VideoTile {...video} onPress={onPress} pressLabel={pressLabel} /> : <VideoTile {...video} />;
  if (tile.isLocal) return pressable;
  if (focused) {
    return (
      <VideoTile
        {...video}
        topLayer={tile.kind === 'screen'}
        cornerAction={
          <IconButton
            icon="EyeOff"
            label="Stop watching"
            size="sm"
            variant="soft"
            onClick={() => {
              stopWatchingTile({ identity: tile.identity, kind: tile.kind as 'screen' | 'camera' });
              onStopped?.();
            }}
          />
        }
        footAction={
          tile.kind === 'screen' ? (
            <RoomShareVolumeButton key={tile.identity} identity={tile.identity} name={tile.name} />
          ) : undefined
        }
      />
    );
  }
  return pressable;
}
