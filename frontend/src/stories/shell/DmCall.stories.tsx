/**
 * DM calls on the Lounge (#848 C4, V3b): the call inline at the top of a conversation (`RoomCall` inline in the
 * `ChatPane` call slot, split and full), absent tiles (not in the call, and ringing), and the `DmCallPrompt` for the
 * modes where you are not in the call. Fed by the pure pieces (`stageTiles`, `absentTiles`) and fake tracks, so no
 * call is needed. Dark and light, at every width.
 */
import { useState, type JSX } from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { AvatarCacheProvider } from '../../contexts/AvatarCacheContext';
import {
  AppFrame,
  ChatPane,
  type ChatPaneCallSize,
  Composer,
  IconButton,
  Island,
  ListSeparator,
  MessageRow,
  MessageText,
  Text,
} from '../../kit';
import type { CallVideo } from '../../data/callVideo';
import type { CallLayout } from '../../data/callLayout';
import { absentTiles, stageTiles, type Member, type VoiceStage } from '../../data/voiceStage';
import type { VoiceRoomPeople, VoiceRoomPerson } from '../../data/voiceRoom';
import { ReplayNoticeView } from '../../shell/lounge/pieces/call/ReplayNotice';
import { RoomCall } from '../../shell/lounge/screens/room/RoomCall';
import { RoomControlsView, RoomNoticeRow } from '../../shell/lounge/screens/room/RoomControls';
import { DmCallPrompt, type DmCallPromptProps } from '../../shell/lounge/screens/room/DmCallPrompt';
import type { ModeName } from '../../theme/derive/derivePalette';
import { text as segments } from '../kit/kitChatData';
import { KitFrameStage } from '../fixtures/kitStory';
import { canvasTrack, fakeCallBarModel, fakeTile, MIC } from '../fixtures/callBarFixtures';

const noop = () => undefined;

const person = (id: string, name: string): VoiceRoomPerson => ({ id, name, avatarFileId: null, deafened: false, serverMuted: false });
const member = (id: string, name: string): Member => ({ id, name, avatarFileId: null });

const YOU = person('me', 'you');
const AIKO = person('u-aiko', 'aiko');
const PRI = person('u-pri', 'pri');
const GROUP = [member('me', 'you'), member('u-aiko', 'aiko'), member('u-pri', 'pri'), member('u-drop', 'dropbear'), member('u-mo', 'mo')];

function peopleOf(list: VoiceRoomPerson[], speaking: string[] = []): VoiceRoomPeople {
  return {
    people: list,
    users: [],
    count: list.length,
    speaking: new Set(speaking),
    youAreHere: true,
    localIdentity: 'me',
    status: 'success',
    isLoading: false,
    error: null,
  };
}

function Page({ mode, themeId, children }: { mode: ModeName; themeId?: string; children: JSX.Element }): JSX.Element {
  const [client] = useState(() => new QueryClient({ defaultOptions: { queries: { retry: false } } }));
  return (
    <QueryClientProvider client={client}>
      <AvatarCacheProvider>
        <KitFrameStage mode={mode} themeId={themeId}>
          <AppFrame>
            <div style={{ flex: '1 1 0', minHeight: 0, display: 'flex', flexDirection: 'column' }}>{children}</div>
          </AppFrame>
        </KitFrameStage>
      </AvatarCacheProvider>
    </QueryClientProvider>
  );
}

const Header = ({ name }: { name: string }) => (
  <div style={{ display: 'flex', alignItems: 'center', gap: 8, padding: 8 }}>
    <IconButton icon="ArrowLeft" label="Back" onClick={noop} />
    <Text variant="title" as="h1" truncate>
      {name}
    </Text>
  </div>
);

const Rows = () => (
  <div style={{ flex: 1, minHeight: 0, overflowY: 'auto', paddingBottom: 16 }}>
    <ListSeparator variant="day" label="Today" />
    {['the call started a minute ago', 'ok joining now', 'can you hear me?', 'yes, loud and clear'].map((line, i) => (
      <MessageRow
        key={line}
        author={i % 2 ? 'you' : 'aiko'}
        avatarColour={i % 2 ? '#5FD49A' : '#FF8FB8'}
        time={`8:${10 + i} PM`}
        body={<MessageText segments={segments(line)} />}
      />
    ))}
  </div>
);

interface DmCallProps {
  mode?: ModeName;
  name?: string;
  /** Who is in the call (you first). */
  people?: VoiceRoomPerson[];
  /** The DM's members: the ones not in the call become absent tiles. */
  members?: Member[];
  ringing?: boolean;
  speaking?: string[];
  remote?: CallVideo['tiles'];
  size?: ChatPaneCallSize;
  ratio?: number;
  /** The layout last chosen. */
  layout?: CallLayout;
  /** Whose replay includes voices. */
  replay?: { id: string; name: string }[];
}

/** An inline DM call in a conversation, its size toggles in the call's header (they work: the size is state). */
function DmCall({
  mode = 'dark',
  name = 'aiko',
  people = [YOU, AIKO],
  members = [],
  ringing = false,
  speaking = [],
  remote = [],
  size: initialSize = 'split',
  ratio: initialRatio = 0.55,
  layout = 'grid',
  replay,
}: DmCallProps): JSX.Element {
  const [focus, setFocus] = useState<string | null>(null);
  const [size, setSize] = useState<ChatPaneCallSize>(initialSize);
  const [ratio, setRatio] = useState(initialRatio);
  const roomPeople = peopleOf(people, speaking);
  const stage: VoiceStage = {
    ...stageTiles({
      people: roomPeople,
      remote: { tiles: remote },
      local: { camera: null, screen: null },
      youId: 'me',
      focusId: focus,
      absent: absentTiles(members, roomPeople, 'me', ringing),
    }),
    people: roomPeople,
    watch: noop,
    stopWatchingTile: noop,
    focusId: focus,
    setFocus,
  };
  const toggles = (
    <>
      <IconButton
        icon="Maximize"
        label={size === 'full' ? 'Show the call with the chat' : 'Make the call full size'}
        onClick={() => setSize(size === 'full' ? 'split' : 'full')}
      />
      <IconButton icon="ChevronUp" label="Hide the call" onClick={() => setSize('hidden')} />
    </>
  );
  return (
    <Page mode={mode}>
      <Island as="main" label={name} padding="none" scroll>
        <ChatPane
          header={<Header name={name} />}
          call={
            <RoomCall
              variant="inline"
              name={name}
              stage={stage}
              layout={layout}
              onLayoutChange={noop}
              communityId={null}
              headerActions={toggles}
              controls={
                <>
                  {replay && (
                    <RoomNoticeRow>
                      <ReplayNoticeView people={replay} onSettings={noop} onDismiss={noop} />
                    </RoomNoticeRow>
                  )}
                  <RoomControlsView model={fakeCallBarModel({ mic: MIC.live })} camera={{ on: false, toggle: noop }} share={{ on: false, toggle: noop }} />
                </>
              }
            />
          }
          callSize={size}
          callRatio={ratio}
          onCallRatio={setRatio}
          list={<Rows />}
          announcement=""
          composer={<Composer label={`Message ${name}`} value="" onChange={noop} onSubmit={noop} cap="phone" />}
        />
      </Island>
    </Page>
  );
}

const SHARE = fakeTile({ watched: true, track: canvasTrack('#2B4C7E', "aiko's screen"), speaking: true, identity: 'u-aiko', name: 'aiko', id: 'u-aiko:screen' });

/** A 1:1 call, you and aiko, inline under the DM header. */
export const Inline1to1 = () => <DmCall speaking={['u-aiko']} />;
export const Inline1to1Light = () => <DmCall mode="light" speaking={['u-aiko']} />;
/** A group DM: two are in, three are not (greyed, "Not in the call"). */
export const InlineGroupAbsent = () => <DmCall name="Squad" people={[YOU, AIKO]} members={GROUP} />;
export const InlineGroupAbsentLight = () => <DmCall mode="light" name="Squad" people={[YOU, AIKO]} members={GROUP} />;
/** You started a group call and it is ringing the others: "Calling…" pulses on their tiles. */
export const InlineRinging = () => <DmCall name="Squad" people={[YOU]} members={GROUP} ringing />;
export const InlineRingingLight = () => <DmCall mode="light" name="Squad" people={[YOU]} members={GROUP} ringing />;
/** Sidebar remembered and nobody has answered: still the grid, with who is being called. */
export const InlineRingingSidebarRemembered = () => (
  <DmCall name="Squad" people={[YOU]} members={GROUP} ringing layout="sidebar" />
);
/** A share on stage in the split, with the strip and the absent member in the grid-less strip. */
export const InlineFocusedShare = () => (
  <DmCall name="Squad" people={[YOU, AIKO, PRI]} members={GROUP.slice(0, 4)} remote={[SHARE]} ratio={0.6} />
);
export const InlineFocusedShareLight = () => (
  <DmCall mode="light" name="Squad" people={[YOU, AIKO, PRI]} members={GROUP.slice(0, 4)} remote={[SHARE]} ratio={0.6} />
);
/** The call full size: the chat is hidden under it. */
export const InlineFull = () => <DmCall name="Squad" people={[YOU, AIKO]} members={GROUP} size="full" />;
export const InlineFullLight = () => <DmCall mode="light" name="Squad" people={[YOU, AIKO]} members={GROUP} size="full" />;
/** The call hidden: only the chat (the screen shows its own strip to bring the call back). */
/** Their replay includes voices: the notice over the call's controls, and the mark on their tile. */
export const InlineReplayVoices = () => (
  <DmCall people={[YOU, { ...AIKO, recordsVoices: true }]} replay={[{ id: 'u-aiko', name: 'aiko' }]} />
);
/** Two people's replays, at the app's own split: a short window keeps the notice to one line, over the controls. */
export const InlineReplayVoicesTwo = () => (
  <DmCall
    name="Squad"
    people={[YOU, { ...AIKO, recordsVoices: true }, { ...PRI, recordsVoices: true }]}
    ratio={0.5}
    replay={[
      { id: 'u-aiko', name: 'aiko' },
      { id: 'u-pri', name: 'pri' },
    ]}
  />
);
export const InlineHidden = () => <DmCall size="hidden" />;
/** The smallest call (25%) with a group: the grid shrinks its tiles and the controls stay reachable. */
export const InlineSmallest = () => <DmCall name="Squad" people={[YOU, AIKO]} members={GROUP} ratio={0.25} />;

// --- the prompt ----------------------------------------------------------------------------------------------

const COLOURS = ['#FF8FB8', '#6FB1F5', '#5FD49A', '#FFA366', '#B79CFF', '#F5D96F', '#7FD6D6'];
const FACES = ['aiko', 'pri', 'dropbear', 'mo', 'lune', 'kestrel', 'juno'].map((name, i) => ({ name, colour: COLOURS[i] }));

function Prompt({ theme = 'dark', themeId, ...props }: { theme?: ModeName; themeId?: string } & DmCallPromptProps): JSX.Element {
  return (
    <Page mode={theme} themeId={themeId}>
      <Island as="main" label="aiko" padding="none" scroll>
        <ChatPane
          header={<Header name="aiko" />}
          list={
            <>
              <div style={{ padding: 12 }}>
                <DmCallPrompt {...props} />
              </div>
              <Rows />
            </>
          }
          announcement=""
        />
      </Island>
    </Page>
  );
}

/** A call you can join: who is in it and Join call. */
export const PromptAvailable = () => <Prompt mode="available" people={FACES.slice(0, 2)} />;
export const PromptAvailableLight = () => <Prompt theme="light" mode="available" people={FACES.slice(0, 2)} />;
/** One person in the call. */
export const PromptAvailableOne = () => <Prompt mode="available" people={FACES.slice(0, 1)} />;
/** Seven in the call: four faces and "+3". */
export const PromptManyPeople = () => <Prompt mode="available" people={FACES} />;
export const PromptManyPeopleLight = () => <Prompt theme="light" mode="available" people={FACES} />;
/** More in the call than the people listed (the rest are still loading): the count says so. */
export const PromptCountBeyondList = () => <Prompt mode="available" people={FACES.slice(0, 4)} count={12} />;
/** aiko is calling: Join and Decline. */
export const PromptRinging = () => <Prompt mode="ringing" caller="aiko" people={FACES.slice(0, 1)} />;
export const PromptRingingLight = () => <Prompt theme="light" mode="ringing" caller="aiko" people={FACES.slice(0, 1)} />;
/** The ring in a red light, a red dark and a green theme: Join call stays green. */
export const PromptRingingFireTruck = () => (
  <Prompt themeId="fire-truck" mode="ringing" caller="aiko" people={FACES.slice(0, 1)} />
);
export const PromptRingingCherryCola = () => (
  <Prompt themeId="cherry-cola" mode="ringing" caller="aiko" people={FACES.slice(0, 1)} />
);
export const PromptRingingPine = () => <Prompt themeId="pine" mode="ringing" caller="aiko" people={FACES.slice(0, 1)} />;
/** A long caller name. */
export const PromptRingingLongName = () => (
  <Prompt mode="ringing" caller="A person with a very long display name that goes on" people={FACES.slice(0, 1)} />
);
/** Your call came back after a reload: nothing to press. */
export const PromptRejoining = () => <Prompt mode="rejoining" />;
export const PromptRejoiningLight = () => <Prompt theme="light" mode="rejoining" />;
/** You are in another call: Join says it moves you. */
export const PromptElsewhere = () => <Prompt mode="available" people={FACES.slice(0, 3)} elsewhere="Movie Night" />;
export const PromptElsewhereLight = () => (
  <Prompt theme="light" mode="available" people={FACES.slice(0, 3)} elsewhere="Movie Night" />
);
export const PromptRingingElsewhere = () => (
  <Prompt mode="ringing" caller="aiko" people={FACES.slice(0, 1)} elsewhere="Movie Night" />
);
