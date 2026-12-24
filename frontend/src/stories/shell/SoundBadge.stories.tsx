/**
 * The soundboard badge on a voice tile (#1309): who is playing what (the kit MediaTile with `sound`).
 */
import type { JSX } from 'react';
import { MediaTile, Stack } from '../../kit';
import { KitStage } from '../fixtures/kitStory';
import { ChatColumn } from '../kit/kitChatFixtures';
import type { ModeName } from '../../theme/derive/derivePalette';

const LONG = 'The extremely long airhorn sound from the Friday night co-op raid';

function Tiles({ mode = 'dark', width = 400 }: { mode?: ModeName; width?: number }): JSX.Element {
  return (
    <KitStage mode={mode}>
      <ChatColumn width={width}>
        <Stack gap="sm">
          <MediaTile kind="avatar" label="Aiko" sound={{ emoji: '📣', name: 'Airhorn' }} />
          <MediaTile kind="avatar" label="Bo" sound={{ emoji: null, name: 'No emoji' }} />
          <MediaTile kind="avatar" label="Cy" status={['deafened', 'muted']} sound={{ emoji: '🎺', name: LONG }} />
          <MediaTile kind="camera" label="Dee" videoRef={() => undefined} sound={{ emoji: '🐸', name: 'Frog' }} />
        </Stack>
      </ChatColumn>
    </KitStage>
  );
}

export const Lounge = () => <Tiles />;
export const LoungeLight = () => <Tiles mode="light" />;
export const LoungePhone = () => <Tiles width={320} />;
