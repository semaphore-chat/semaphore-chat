/**
 * The voice room before you are in it: the room's name and who is here, their avatars as the stage, and the join
 * controls for what you may do here (`voiceJoinMode`): Join room and Join muted, Listen in, or the reason there is no
 * button. Nothing joins by itself: the only join is a press. Presentational; `VoiceRoom` connects it.
 */
import type { JSX } from 'react';
import { Button, IconButton, Stack, StageLayout, Text } from '../../../../kit';
import type { VoiceJoinMode } from '../../../../data/voiceJoin';
import { replayMarkLine } from '../../../../data/replayNotice';
import type { VoiceRoomPerson } from '../../../../data/voiceRoom';
import { AvatarPersonTile } from './RoomTile';
import { hereLine } from './RoomCall';

export interface RoomPreJoinProps {
  name: string;
  people: readonly VoiceRoomPerson[];
  /** Your user id: your own replay mark says "Your". */
  youId?: string | null;
  count: number;
  mode: VoiceJoinMode;
  /** A saved connection is being recovered into this room: nothing to join meanwhile. */
  rejoining: boolean;
  /** The room of the call you are in now, if it is elsewhere ("Joining moves you from <room>"). */
  elsewhere: string | null;
  /** A join from this screen is running. */
  joining: boolean;
  /** Some other join is running (another room's card, Retry, a recovery): nothing here can start one. */
  locked?: boolean;
  onJoin(options?: { startMuted?: boolean }): void;
  /** A phone's way out of the room without joining (nothing else is on screen there). */
  onBack?: () => void;
}

export function RoomPreJoin({
  name,
  people,
  youId = null,
  count,
  mode,
  rejoining,
  elsewhere,
  joining,
  locked = false,
  onJoin,
  onBack,
}: RoomPreJoinProps): JSX.Element {
  const unavailable = rejoining || joining || locked;
  const buttons =
    mode === 'full' ? (
      <>
        <Button variant="primary" disabled={unavailable} loading={joining} onClick={() => onJoin()}>
          Join room
        </Button>
        <Button variant="soft" disabled={unavailable} onClick={() => onJoin({ startMuted: true })}>
          Join muted
        </Button>
      </>
    ) : mode === 'listen-only' ? (
      <Button variant="primary" disabled={unavailable} loading={joining} onClick={() => onJoin({ startMuted: true })}>
        Listen in
      </Button>
    ) : null;

  return (
    <StageLayout
      inIsland
      stageLabel={name}
      header={
        <Stack fill direction="row" gap="sm">
          {onBack !== undefined && <IconButton icon="ArrowLeft" label="Back to the community" variant="ghost" onClick={onBack} />}
          <Stack fill gap="xs">
            <Text variant="title" as="h1" truncate>
              {name}
            </Text>
            <Text variant="meta" tone="secondary">
              {hereLine(count)}
            </Text>
          </Stack>
        </Stack>
      }
      stage={
        people.length > 0 ? (
          <div
            data-testid="lounge-room-prejoin"
            style={{
              display: 'grid',
              gridTemplateColumns: 'repeat(auto-fit, minmax(min(100%, 160px), 220px))',
              justifyContent: 'center',
              gap: 12,
              alignContent: 'safe center',
              width: '100%',
              maxHeight: '100%',
              padding: 4,
              boxSizing: 'border-box',
              overflowY: 'auto',
            }}
          >
            {people.map((person) => (
              <AvatarPersonTile
                key={person.id}
                name={person.name}
                avatarFileId={person.avatarFileId}
                deafened={person.deafened}
                serverMuted={person.serverMuted}
                replayNote={replayMarkLine(person, youId)}
              />
            ))}
          </div>
        ) : (
          <div data-testid="lounge-room-prejoin">
            <Text tone="secondary">The room is empty.</Text>
          </div>
        )
      }
      controls={
        <div style={{ display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 8, textAlign: 'center' }}>
          <Stack direction="row" gap="md" wrap>
            {buttons}
            {mode === 'none' && <Text tone="secondary">{"You can't join this room"}</Text>}
          </Stack>
          {rejoining && (
            <div role="status">
              <Text variant="meta" tone="secondary">
                Reconnecting…
              </Text>
            </div>
          )}
          {elsewhere !== null && mode !== 'none' && !rejoining && (
            <Text variant="meta" tone="secondary">{`Joining moves you from ${elsewhere}`}</Text>
          )}
        </div>
      }
    />
  );
}
