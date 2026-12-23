/**
 * One tile of the voice room's stage (`StageTile`, from `data/voiceStage`):
 *
 * - a watched remote video or one of your own tracks is a `VideoTile` (your own camera mirrored);
 * - a share or camera that is published but not watched is offered, with a "Watch" action that watches it and, for a
 *   share, puts it on stage (nothing is received until someone presses it, as in the classic app);
 * - a watched tile in the strip or the grid is pressable ("Show <name> on stage"); the focused remote one has
 *   "Stop watching";
 * - a person with no video is an avatar tile. Deafened and server-muted are marks on every kind;
 * - a DM member who is not in the call is an absent tile: greyed, "Calling…" (pulsing) while the call rings them and
 *   "Not in the call" otherwise. It has no menu, no Watch and no actions.
 */
import type { JSX } from 'react';
import { Button, MediaTile, Stack, type MediaTileStatus } from '../../../../kit';
import type { StageTile, VoiceStage } from '../../../../data/voiceStage';
import { useSoundBadge } from '../../../../data/soundboard';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { VideoTile } from '../../call/VideoTile';
import { RoomShareVolumeButton } from './RoomUserMenu';

export type RoomTileStage = Pick<VoiceStage, 'watch' | 'stopWatchingTile' | 'setFocus'>;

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
  onOpenActions,
  absent,
  sound,
}: {
  name: string;
  avatarFileId: string | null;
  speaking?: boolean;
  deafened?: boolean;
  serverMuted?: boolean;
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
}: {
  tile: StageTile;
  stage: RoomTileStage;
  /** This is the tile on stage (with "Stop watching"), not one of the strip or grid. */
  focused?: boolean;
  /** A right-click (or the menu key) on the tile: open the person's menu at that point. */
  onOpenActions?: (at: { x: number; y: number }) => void;
}): JSX.Element {
  const { watch, stopWatchingTile, setFocus } = stage;
  const status = marksOf(tile);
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
          onClick={() => watch({ identity: tile.identity, kind: 'camera' })}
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
        sound={sound}
        onOpenActions={onOpenActions}
        action={
          <Button
            variant="soft"
            size="sm"
            aria-label={`Watch ${tile.name}'s ${what}`}
            onClick={() => {
              watch({ identity: tile.identity, kind: tile.kind as 'screen' | 'camera' });
              if (tile.kind === 'screen') setFocus(tile.id);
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
    sound,
    mirrored: tile.isLocal && tile.kind === 'camera',
    label: tile.isLocal && tile.kind === 'screen' ? 'Your screen' : undefined,
    onOpenActions,
  };
  if (tile.isLocal) return <VideoTile {...video} />;
  if (focused) {
    return (
      <VideoTile
        {...video}
        topLayer={tile.kind === 'screen'}
        action={
          <Stack direction="row" gap="xs" wrap>
            <Button
              variant="soft"
              size="sm"
              onClick={() => {
                stopWatchingTile({ identity: tile.identity, kind: tile.kind as 'screen' | 'camera' });
                setFocus(null);
              }}
            >
              Stop watching
            </Button>
            {tile.kind === 'screen' && (
              <RoomShareVolumeButton key={tile.identity} identity={tile.identity} name={tile.name} />
            )}
          </Stack>
        }
      />
    );
  }
  return <VideoTile {...video} onPress={() => setFocus(tile.id)} pressLabel={`Show ${tile.name} on stage`} />;
}
