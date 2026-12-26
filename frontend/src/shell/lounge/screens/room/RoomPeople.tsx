/**
 * The People list of the voice room, the body of the stage layout's "People" Sheet: one row per person, with their
 * picture, name, whether they are speaking, the deafened and server-muted marks, and the button that opens their
 * menu (the visible keyboard path to it; a right-click on their tile opens the same menu). Escape and Close are the
 * Sheet's.
 */
import type { JSX } from 'react';
import { Avatar, Icon, IconButton, InfoMark, ListRow, Stack, personColour } from '../../../../kit';
import { replayMarkLine } from '../../../../data/replayNotice';
import type { VoiceRoomPerson } from '../../../../data/voiceRoom';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';

function PersonRow({
  person,
  speaking,
  onOpenMenu,
  youId,
}: {
  youId: string | null;
  person: VoiceRoomPerson;
  speaking: boolean;
  onOpenMenu(person: VoiceRoomPerson, anchor: HTMLElement): void;
}): JSX.Element {
  const { blobUrl } = useAuthenticatedImage(person.avatarFileId);
  const replayNote = replayMarkLine(person, youId);
  return (
    <ListRow
      primary={person.name}
      secondary={speaking ? 'Speaking' : undefined}
      leading={<Avatar name={person.name} src={blobUrl ?? undefined} colour={personColour(person.id)} size="md" decorative />}
      trailing={
        <Stack direction="row" gap="xs">
          {replayNote && <InfoMark icon="History" label={replayNote} />}
          {person.deafened && <Icon name="HeadphoneOff" size="sm" tone="secondary" label="Deafened" />}
          {person.serverMuted && <Icon name="MicOff" size="sm" tone="secondary" label="Server muted" />}
          <IconButton
            icon="Ellipsis"
            label={`More options for ${person.name}`}
            size="sm"
            variant="ghost"
            onClick={(event) => onOpenMenu(person, event.currentTarget)}
          />
        </Stack>
      }
    />
  );
}

export function RoomPeople({
  people,
  speaking,
  onOpenMenu,
  youId = null,
}: {
  youId?: string | null;
  people: readonly VoiceRoomPerson[];
  speaking: ReadonlySet<string>;
  onOpenMenu(person: VoiceRoomPerson, anchor: HTMLElement): void;
}): JSX.Element {
  return (
    <ul style={{ listStyle: 'none', margin: 0, padding: 0 }} aria-label="People in the room">
      {people.map((person) => (
        <li key={person.id}>
          <PersonRow youId={youId} person={person} speaking={speaking.has(person.id)} onOpenMenu={onOpenMenu} />
        </li>
      ))}
    </ul>
  );
}
