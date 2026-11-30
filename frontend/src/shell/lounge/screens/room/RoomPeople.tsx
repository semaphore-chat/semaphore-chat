/**
 * The People list of the voice room, the body of the stage layout's "People" Sheet: one row per person, with their
 * picture, name, whether they are speaking, and the deafened and server-muted marks. Escape and Close are the Sheet's.
 */
import type { JSX } from 'react';
import { Avatar, Icon, ListRow, personColour } from '../../../../kit';
import type { VoiceRoomPerson } from '../../../../data/voiceRoom';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';

function PersonRow({ person, speaking }: { person: VoiceRoomPerson; speaking: boolean }): JSX.Element {
  const { blobUrl } = useAuthenticatedImage(person.avatarFileId);
  return (
    <ListRow
      primary={person.name}
      secondary={speaking ? 'Speaking' : undefined}
      leading={<Avatar name={person.name} src={blobUrl ?? undefined} colour={personColour(person.id)} size="md" decorative />}
      trailing={
        person.deafened || person.serverMuted ? (
          <>
            {person.deafened && <Icon name="HeadphoneOff" size="sm" tone="secondary" label="Deafened" />}
            {person.serverMuted && <Icon name="MicOff" size="sm" tone="secondary" label="Server muted" />}
          </>
        ) : undefined
      }
    />
  );
}

export function RoomPeople({
  people,
  speaking,
}: {
  people: readonly VoiceRoomPerson[];
  speaking: ReadonlySet<string>;
}): JSX.Element {
  return (
    <ul style={{ listStyle: 'none', margin: 0, padding: 0 }} aria-label="People in the room">
      {people.map((person) => (
        <li key={person.id}>
          <PersonRow person={person} speaking={speaking.has(person.id)} />
        </li>
      ))}
    </ul>
  );
}
