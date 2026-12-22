/**
 * The soundboard badge on a voice tile (#1309): who is playing what. The Lounge's kit MediaTile with `sound`, and
 * the classic VideoTile, which reads it from the app's `soundEvents` (fed here with a track play that never ends).
 */
import { useEffect, type JSX } from 'react';
import { MediaTile, Stack } from '../../kit';
import VideoTile from '../../components/Voice/VideoTile';
import { soundEvents } from '../../features/voice/soundEventPlayer';
import { KitStage } from '../fixtures/kitStory';
import { ChatColumn } from '../kit/kitChatFixtures';
import { defineComponent } from '../fixtures/componentStory';
import { bigCommunityScenario } from '../fixtures/scenarios';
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

const participant = { identity: 'badge-user', name: 'Aiko', metadata: '' };

function ClassicTile({ unwatched }: { unwatched?: 'camera' | 'screen' }): JSX.Element {
  useEffect(() => {
    void soundEvents.played(
      {
        playId: 'story',
        channelId: 'story',
        communityId: 'story',
        userId: participant.identity,
        soundId: 'story',
        fileId: 'story',
        name: LONG,
        emoji: '📣',
        carrier: 'track',
      },
      { own: true, track: { ended: new Promise(() => undefined), stop: () => undefined } },
    );
    return () => soundEvents.stopAll();
  }, []);
  return (
    <div style={{ aspectRatio: '16 / 9', maxWidth: '30rem' }}>
      <VideoTile
        participant={participant as never}
        isPlaceholder={unwatched !== undefined}
        placeholderType={unwatched}
        onWatch={unwatched === undefined ? undefined : () => undefined}
      />
    </div>
  );
}

/** The classic call's tile with the longest name. */
export const Classic = defineComponent(bigCommunityScenario, () => <ClassicTile />, { maxWidth: false });
/** On a tile offering their camera, and on one offering a screen share that is their only tile. */
export const ClassicUnwatchedCamera = defineComponent(bigCommunityScenario, () => <ClassicTile unwatched="camera" />, {
  maxWidth: false,
});
export const ClassicUnwatchedScreen = defineComponent(bigCommunityScenario, () => <ClassicTile unwatched="screen" />, {
  maxWidth: false,
});
