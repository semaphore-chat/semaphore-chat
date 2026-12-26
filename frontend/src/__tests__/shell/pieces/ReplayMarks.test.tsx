/** The replay mark beside a person: the sentence as its name and tooltip, shown by a press (touch). */
import { describe, expect, it, vi } from 'vitest';
import { screen } from '@testing-library/react';

vi.mock('../../../hooks/useAuthenticatedImage', () => ({ useAuthenticatedImage: () => ({ blobUrl: null }) }));

import { RoomPeople } from '../../../shell/lounge/screens/room/RoomPeople';
import { AvatarPersonTile } from '../../../shell/lounge/screens/room/RoomTile';
import { VoiceRoomCard } from '../../../shell/lounge/pieces/community/VoiceRoomCard';
import { MediaTile } from '../../../kit';
import { toVoiceRoomPerson } from '../../../data/voiceRoom';
import { replayMarkLine } from '../../../data/replayNotice';
import { renderWithKit } from '../../test-utils/renderWithKit';

const person = (id: string, name: string, recordsVoices?: boolean) => ({
  id,
  name,
  avatarFileId: null,
  deafened: false,
  serverMuted: false,
  ...(recordsVoices !== undefined && { recordsVoices }),
});
const noop = () => undefined;

describe('the replay mark', () => {
  it('absent means no', () => {
    expect(replayMarkLine(person('u1', 'Mike'), 'me')).toBeUndefined();
    expect(toVoiceRoomPerson({ id: 'u1', username: 'mike', isDeafened: false } as never).recordsVoices).toBeFalsy();
  });

  it('is in the people list, for others and for you, and never shows who allows it', async () => {
    const { user } = renderWithKit(
      <RoomPeople
        youId="me"
        people={[person('me', 'you', true), person('u1', 'Mike', true), person('u2', 'Ana')]}
        speaking={new Set()}
        onOpenMenu={noop}
      />,
    );
    expect(screen.getByRole('button', { name: 'Your replay includes voices' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: "Ana's replay includes voices" })).toBeNull();
    await user.click(screen.getByRole('button', { name: "Mike's replay includes voices" }));
    expect(await screen.findByRole('dialog', { name: "Mike's replay includes voices" })).toHaveTextContent(
      "Mike's replay includes voices",
    );
  });

  it('is a button on an avatar tile, and part of the name of a pressable tile', () => {
    renderWithKit(
      <>
        <AvatarPersonTile name="Mike" avatarFileId={null} replayNote="Mike's replay includes voices" />
        <MediaTile
          kind="camera"
          label="Ana"
          replayNote="Ana's replay includes voices"
          onPress={noop}
          pressLabel="Show Ana on stage"
        />
      </>,
    );
    expect(screen.getByRole('button', { name: "Mike's replay includes voices" })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: "Show Ana on stage, Ana's replay includes voices" })).toBeInTheDocument();
  });

  it('is beside a person under a voice room, apart from the row', () => {
    renderWithKit(
      <VoiceRoomCard
        name="Squad Up"
        people={[person('u1', 'Mike', true), person('u2', 'Ana')]}
        youId="me"
        speaking={new Set()}
        youAreHere={false}
        open={false}
        canJoin
        joining={false}
        onJoin={noop}
        onOpen={noop}
        onPersonActions={noop}
      />,
    );
    expect(screen.getByRole('button', { name: 'Options for Mike' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: "Mike's replay includes voices" })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: "Ana's replay includes voices" })).toBeNull();
  });
});
