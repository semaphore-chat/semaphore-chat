/**
 * The Lounge voice room (shell/lounge/screens/room): before you join (every join mode, your call elsewhere, an empty
 * room, rejoining after a reload) and in the call (a lone tile, a grid of nine, a focused share with the strip, an
 * offered share, your own camera and share, the People Sheet, a long room name), dark and light. The room sits alone
 * in an island, as the stage template puts it at every width. Fed by the pure pieces (`stageTiles`) and fake tracks
 * (canvas pictures, no LiveKit), so no call is needed.
 */
import { MIC_TURNED_OFF_MESSAGE } from '../../features/voice/callMic';
import { useEffect, useRef, useState, type JSX, type ReactNode } from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { AvatarCacheProvider } from '../../contexts/AvatarCacheContext';
import { AppFrame, Island, useToasts } from '../../kit';
import type { CallVideo } from '../../data/callVideo';
import type { ConnectionStats } from '../../data/connectionQuality';
import { describeConnectionQuality, type QualityInfo } from '../../features/voice/connectionQuality';
import { stageTiles, type VoiceStage } from '../../data/voiceStage';
import type { VoiceRoomPeople, VoiceRoomPerson } from '../../data/voiceRoom';
import { RoomCall } from '../../shell/lounge/screens/room/RoomCall';
import { RoomConnectionView } from '../../shell/lounge/screens/room/RoomConnection';
import { RoomControlsView, type RoomMoreAction } from '../../shell/lounge/screens/room/RoomControls';
import { RoomOverlay } from '../../shell/lounge/screens/room/RoomOverlay';
import { RoomSoundboardView } from '../../shell/lounge/screens/room/RoomSoundboard';
import { RoomVoiceSettingsView, type RoomVoiceSettingsViewProps } from '../../shell/lounge/screens/room/RoomVoiceSettings';
import type { SoundboardSound } from '../../data/soundboard';
import { RoomPreJoin, type RoomPreJoinProps } from '../../shell/lounge/screens/room/RoomPreJoin';
import type { ModeName } from '../../theme/derive/derivePalette';
import { KitFrameStage } from '../fixtures/kitStory';
import { canvasTrack, fakeCallBarModel, fakeTile, LONG_PLACE, MIC } from '../fixtures/callBarFixtures';

const noop = () => undefined;

const person = (id: string, name: string, extra: Partial<VoiceRoomPerson> = {}): VoiceRoomPerson => ({
  id,
  name,
  avatarFileId: null,
  deafened: false,
  serverMuted: false,
  ...extra,
});

const NAMES = ['aiko', 'pri', 'dropbear', 'mo', 'lune', 'kestrel', 'juno', 'ravi'];
const YOU = person('me', 'you');
const SOME = [
  person('u-aiko', 'aiko'),
  person('u-pri', 'pri', { deafened: true }),
  person('u-drop', 'dropbear', { serverMuted: true }),
];
const NINE = [YOU, ...NAMES.map((name) => person(`u-${name}`, name, name === 'pri' ? { deafened: true } : {}))];

function peopleOf(list: VoiceRoomPerson[], extra: Partial<VoiceRoomPeople> = {}): VoiceRoomPeople {
  return {
    people: list,
    users: [],
    count: list.length,
    speaking: new Set(),
    youAreHere: false,
    localIdentity: 'me',
    status: 'success',
    isLoading: false,
    error: null,
    ...extra,
  };
}

function Island1({ mode, children }: { mode: ModeName; children: JSX.Element }): JSX.Element {
  // The tiles read people's pictures through a query (none here: no file ids).
  const [client] = useState(() => new QueryClient({ defaultOptions: { queries: { retry: false } } }));
  return (
    <QueryClientProvider client={client}>
      <AvatarCacheProvider>
        <KitFrameStage mode={mode}>
          <AppFrame>
            {/* Takes the frame's height, as the stage template's centre does. */}
            <div
              style={{
                flex: '1 1 0',
                minHeight: 0,
                display: 'flex',
                flexDirection: 'column',
              }}
            >
              <Island as="main" label="Squad Up" padding="none" scroll>
                {children}
              </Island>
            </div>
          </AppFrame>
        </KitFrameStage>
      </AvatarCacheProvider>
    </QueryClientProvider>
  );
}

// --- before joining -----------------------------------------------------------------------------------------

function PreJoin({ theme = 'dark', ...props }: { theme?: ModeName } & Partial<RoomPreJoinProps>): JSX.Element {
  return (
    <Island1 mode={theme}>
      <RoomPreJoin
        name="Squad Up"
        people={SOME}
        count={SOME.length}
        mode="full"
        rejoining={false}
        elsewhere={null}
        joining={false}
        onJoin={noop}
        {...props}
      />
    </Island1>
  );
}

/** Join room and Join muted. */
export const PreJoinFull = () => <PreJoin />;
export const PreJoinFullLight = () => <PreJoin theme="light" />;
/** You may listen but not speak: one "Listen in". */
export const PreJoinListenOnly = () => <PreJoin mode="listen-only" />;
/** You may not connect: the reason, no button. */
export const PreJoinNone = () => <PreJoin mode="none" />;
/** Your call is elsewhere: joining moves you. */
export const PreJoinConnectedElsewhere = () => <PreJoin elsewhere="Movie Night" />;
export const PreJoinEmpty = () => <PreJoin people={[]} count={0} />;
/** A saved connection is being recovered after a reload: nothing to press. */
export const PreJoinRejoining = () => <PreJoin rejoining />;
/** A long room name and nine people waiting. */
export const PreJoinLongName = () => (
  <PreJoin
    name={LONG_PLACE.name}
    people={NINE.slice(1)}
    count={8}
    elsewhere="The other long room name that also goes on and on"
  />
);

// --- in the call --------------------------------------------------------------------------------------------

interface CallProps {
  reconnecting?: boolean;
  /** The app's notice, as a failed camera or share raises it. */
  notice?: string;
  micNotice?: string | null;
  mode?: ModeName;
  name?: string;
  people?: VoiceRoomPerson[];
  speaking?: string[];
  remote?: CallVideo['tiles'];
  camera?: boolean;
  share?: boolean;
  focusId?: string | null;
  peopleOpen?: boolean;
  cameraOn?: boolean;
  soundboard?: boolean;
  /** The soundboard Popover open above its button (tablet and desktop). */
  boardOpen?: boolean;
  /** Your share is recorded for replay: the Capture replay button. */
  capture?: boolean;
  /** The voice settings cog after the soundboard. */
  voiceSettings?: boolean;
  /** The voice settings Popover open above its cog (tablet and desktop). */
  settingsOpen?: boolean;
  more?: readonly RoomMoreAction[];
  moreOpen?: boolean;
  /** A join for this room is running (from a card): "Joining…" in the controls. */
  joining?: boolean;
  /** The header's connection control; the default is a good, direct connection. */
  connection?: ReactNode;
}

const BOARD_SOUNDS: SoundboardSound[] = ['Airhorn', 'Bruh', 'Sad trombone', 'Applause', 'Robot', 'Frog'].map(
  (name, index) => ({
    id: `s-${index}`,
    fileId: `f-${index}`,
    name,
    emoji: ['📣', '😂', '🎺', '🎉', '🤖', null][index],
  }),
);

const DIRECT: ConnectionStats = { pingMs: 42, route: 'Direct' };
const RELAY: ConnectionStats = { pingMs: 68, route: 'Relay' };

/** The header's connection control with its panel state (the view is controlled, as the room's is). */
function Connection({
  info,
  stats,
  initialOpen = false,
}: {
  info: QualityInfo;
  stats: ConnectionStats;
  initialOpen?: boolean;
}): JSX.Element {
  const [open, setOpen] = useState(initialOpen);
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const host = useRef<HTMLSpanElement>(null);
  // Open from the start: the popover needs its control, so take it once it is on screen.
  useEffect(() => {
    if (initialOpen) setAnchor(host.current?.querySelector('button') ?? null);
  }, [initialOpen]);
  return (
    <span ref={host} style={{ display: 'contents' }}>
      <RoomConnectionView
        info={info}
        stats={stats}
        open={open}
        anchor={anchor}
        onOpen={(element) => {
          setAnchor(element);
          setOpen(true);
        }}
        onClose={() => setOpen(false)}
        onOpenDebug={() => undefined}
      />
    </span>
  );
}

const SETTINGS_DEVICES: RoomVoiceSettingsViewProps = {
  inputs: [
    { deviceId: 'mic-1', label: 'Microphone 1 (Fake Audio Input 1)' },
    { deviceId: 'mic-2', label: 'Microphone 2 (Fake Audio Input 2)' },
  ],
  outputs: [
    { deviceId: 'speaker-1', label: 'Speakers 1 (Fake Audio Output 1)' },
    { deviceId: 'speaker-2', label: 'Speakers 2 (Fake Audio Output 2)' },
  ],
  cameras: [
    { deviceId: 'camera-1', label: 'Camera 1 (Fake Video Input 1)' },
    { deviceId: 'camera-2', label: 'Camera 2 (Fake Video Input 2)' },
  ],
  selected: { input: 'mic-2', output: 'speaker-1', camera: 'camera-1' },
  outputSupported: true,
  labelled: true,
  connected: true,
  camera: true,
  canSpeak: true,
  micLevel: 46,
  threshold: 24,
  onAllowMicrophone: noop,
  onSelectInput: noop,
  onSelectOutput: noop,
  onSelectCamera: noop,
  onMoreSettings: noop,
};

const SHARE = fakeTile({
  watched: true,
  track: canvasTrack('#2B4C7E', "dropbear's screen"),
  speaking: true,
});

function Call({
  mode = 'dark',
  name = 'Squad Up',
  people = [YOU, ...SOME],
  speaking = [],
  remote = [],
  camera = false,
  share = false,
  focusId = null,
  peopleOpen = false,
  cameraOn = camera,
  soundboard = false,
  boardOpen = false,
  capture = false,
  voiceSettings = false,
  settingsOpen = false,
  more,
  moreOpen = false,
  joining = false,
  micNotice = null,
  reconnecting = false,
  notice,
  connection = <Connection info={describeConnectionQuality('good')} stats={DIRECT} />,
}: CallProps): JSX.Element {
  const [focus, setFocus] = useState<string | null>(focusId);
  const [boardAnchor, setBoardAnchor] = useState<HTMLElement | null>(null);
  const [settingsAnchor, setSettingsAnchor] = useState<HTMLElement | null>(null);
  useEffect(() => {
    if (boardOpen) setBoardAnchor(document.querySelector<HTMLElement>('[aria-label="Open soundboard"]'));
  }, [boardOpen]);
  useEffect(() => {
    if (settingsOpen) setSettingsAnchor(document.querySelector<HTMLElement>('[aria-label="Voice settings"]'));
  }, [settingsOpen]);
  const roomPeople = peopleOf(people, {
    youAreHere: true,
    speaking: new Set(speaking),
  });
  const stage: VoiceStage = {
    ...stageTiles({
      people: roomPeople,
      remote: { tiles: remote },
      local: {
        camera: camera ? canvasTrack('#7E2B5C', 'you') : null,
        screen: share ? canvasTrack('#2B7E4C', 'your screen') : null,
      },
      youId: 'me',
      focusId: focus,
    }),
    people: roomPeople,
    watch: noop,
    stopWatchingTile: noop,
    focusId: focus,
    setFocus,
  };
  return (
    <Island1 mode={mode}>
      <>
        <RoomCall
          name={name}
          stage={stage}
          connection={connection}
          communityId="c-story"
          peopleOpen={peopleOpen}
          controls={
            <RoomControlsView
              model={fakeCallBarModel({
                mic: micNotice ? MIC.muted : MIC.live,
                micNotice,
                sharingScreen: share,
                ...(reconnecting && { phase: 'reconnecting' as const, reconnectAttempt: 2 }),
              })}
              camera={{ on: cameraOn, toggle: noop }}
              share={{ on: share, toggle: noop }}
              soundboard={soundboard ? { open: false, onOpen: noop } : undefined}
              voiceSettings={voiceSettings || settingsOpen ? { open: settingsOpen, onOpen: noop } : undefined}
              capture={capture ? { open: false, onOpen: noop } : undefined}
              more={more}
              moreOpen={moreOpen}
              joining={joining}
            />
          }
        />
        {notice && <Notice message={notice} />}
        {boardOpen && (
          <RoomOverlay open anchor={boardAnchor} title="Soundboard" onClose={noop}>
            <RoomSoundboardView status="ready" sounds={BOARD_SOUNDS} play={noop} retry={noop} />
          </RoomOverlay>
        )}
        {settingsOpen && (
          <RoomOverlay open anchor={settingsAnchor} title="Voice settings" onClose={noop}>
            <RoomVoiceSettingsView {...SETTINGS_DEVICES} />
          </RoomOverlay>
        )}
      </>
    </Island1>
  );
}

/** Raises the toast the shell shows for the app's notice (ShellEffects). */
function Notice({ message }: { message: string }): null {
  const toasts = useToasts();
  useEffect(() => {
    toasts.show({ id: message, message, tone: 'danger' });
  }, [message, toasts]);
  return null;
}

const cameraOf = (name: string, colour: string) =>
  fakeTile({
    id: `u-${name}:camera`,
    identity: `u-${name}`,
    name,
    kind: 'camera',
    watched: true,
    track: canvasTrack(colour, name),
  });
const SHARE_PEOPLE = [YOU, person('u-drop', 'dropbear'), person('u-pri', 'pri'), person('u-aiko', 'aiko')];

/** Just you: one tile, as large as the stage holds. */
export const CallGridAlone = () => <Call people={[YOU]} />;
/** Four people in a grid. */
export const CallGrid = () => <Call speaking={['u-aiko']} />;
export const CallGridLight = () => <Call mode="light" speaking={['u-aiko']} />;
/** Nine people: the grid shrinks its tiles and scrolls inside the stage if it must. */
export const CallGridOfNine = () => <Call people={NINE} speaking={['u-mo']} />;
/** dropbear's share on stage, everyone else in the strip, a camera watched. */
export const CallFocusedShareWithStrip = () => (
  <Call people={SHARE_PEOPLE} remote={[SHARE, cameraOf('pri', '#7E5C2B')]} speaking={['u-drop']} />
);
export const CallFocusedShareLight = () => (
  <Call mode="light" people={SHARE_PEOPLE} remote={[SHARE, cameraOf('pri', '#7E5C2B')]} />
);
/** A share nobody watches yet: the Watch action on its tile (nothing is received until pressed). */
export const CallOfferedShare = () => <Call people={SHARE_PEOPLE} remote={[fakeTile({ watched: false })]} />;
/** A published camera nobody watches yet: Watch under the person's avatar (nothing is received until pressed). */
export const CallOfferedCamera = () => (
  <Call
    people={SHARE_PEOPLE}
    remote={[
      fakeTile({
        id: 'u-pri:camera',
        identity: 'u-pri',
        name: 'pri',
        kind: 'camera',
        watched: false,
      }),
    ]}
  />
);
/** Your own camera (mirrored) and your own share. */
export const CallOwnCameraAndShare = () => <Call people={SHARE_PEOPLE} camera share />;
/** The People Sheet open: marks and who is speaking. */
export const CallPeopleOpen = () => <Call peopleOpen speaking={['u-aiko']} />;
/** The longest room name, a share, and the strip. */
export const CallLongName = () => (
  <Call
    name={LONG_PLACE.name}
    people={SHARE_PEOPLE}
    remote={[SHARE, cameraOf('pri', '#7E5C2B'), cameraOf('aiko', '#2B7E4C')]}
  />
);

/** The stage while its join runs (started from a card): the controls say "Joining…", never an enabled Join. */
export const CallJoining = () => <Call people={SHARE_PEOPLE} joining />;

/** A reconnect left the mic off: the notice takes its own line above the controls. */
export const CallMicTurnedOff = () => <Call micNotice={MIC_TURNED_OFF_MESSAGE} />;

/** Reconnecting: camera and Share are unavailable (the tooltip says why). */
export const CallControlsReconnecting = () => <Call reconnecting />;

/** The same in the phone's More sheet: the Share row says why it is off. */
export const CallControlsReconnectingMore = () => (
  <Call reconnecting more={[{ id: 'share', label: 'Share your screen', icon: 'ScreenShare', onSelect: noop }]} moreOpen />
);

/** The camera was refused: the app's notice says why. */
export const CallCameraBlocked = () => <Call notice="Couldn't open your camera. Check the browser's permission and try again." />;

/** A share the system refused (closing the browser's picker shows nothing). */
export const CallShareRefused = () => (
  <Call notice="Couldn't share your screen. Check the browser's and the system's permission." />
);

/** The header's connection control: every quality the call can report. */
export const CallConnectionExcellent = () => (
  <Call connection={<Connection info={describeConnectionQuality('excellent')} stats={DIRECT} />} />
);
export const CallConnectionGood = () => (
  <Call connection={<Connection info={describeConnectionQuality('good')} stats={DIRECT} />} />
);
export const CallConnectionPoor = () => (
  <Call connection={<Connection info={describeConnectionQuality('poor')} stats={RELAY} />} />
);
export const CallConnectionLost = () => (
  <Call connection={<Connection info={describeConnectionQuality('lost')} stats={{ pingMs: null, route: null }} />} />
);
/** Not measured yet: no bars lit, "Measuring…". */
export const CallConnectionMeasuring = () => (
  <Call connection={<Connection info={describeConnectionQuality('unknown')} stats={{ pingMs: null, route: null }} />} />
);
/** The room is reconnecting: no bars lit, "Reconnecting…". */
export const CallConnectionReconnecting = () => (
  <Call connection={<Connection info={describeConnectionQuality('good', true)} stats={RELAY} />} />
);

/** The connection panel open above its control (tablet and desktop): quality, ping and route. */
export const CallConnectionOpen = () => (
  <Call connection={<Connection info={describeConnectionQuality('good')} stats={DIRECT} initialOpen />} />
);
CallConnectionOpen.meta = { viewports: ['tablet', 'desktop'] };

/** The panel before the first stats arrive: the ping and route show a dash. */
export const CallConnectionOpenMeasuring = () => (
  <Call
    connection={
      <Connection info={describeConnectionQuality('unknown')} stats={{ pingMs: null, route: null }} initialOpen />
    }
  />
);
CallConnectionOpenMeasuring.meta = { viewports: ['tablet', 'desktop'] };

/** On a phone the panel is the Sheet, named Connection. */
export const CallConnectionPhone = () => (
  <Call connection={<Connection info={describeConnectionQuality('poor')} stats={RELAY} initialOpen />} />
);
CallConnectionPhone.meta = { viewports: ['phone'] };

/** The header at 360 px with the longest room name: the name gives way, the bars and the buttons stay. */
export const CallConnectionNarrow360 = () => (
  <div style={{ width: 360, height: '100vh' }}>
    <Call
      name={LONG_PLACE.name}
      connection={<Connection info={describeConnectionQuality('poor')} stats={RELAY} />}
    />
  </div>
);
CallConnectionNarrow360.meta = { viewports: ['phone'] };

/** The light theme: the bars and the open panel. */
export const CallConnectionLight = () => (
  <Call
    mode="light"
    connection={<Connection info={describeConnectionQuality('excellent')} stats={DIRECT} initialOpen />}
  />
);
CallConnectionLight.meta = { viewports: ['desktop'] };

/** The controls row on a wider layout: the soundboard after Share (tablet and desktop). */
export const ControlsSoundboard = () => <Call people={SHARE_PEOPLE} soundboard />;
ControlsSoundboard.meta = { viewports: ['tablet', 'desktop'] };
export const ControlsSoundboardLight = () => <Call mode="light" people={SHARE_PEOPLE} soundboard />;
ControlsSoundboardLight.meta = { viewports: ['tablet', 'desktop'] };

/** The soundboard open above its control: the Popover sits over the button and flips off the stage edge. */
export const ControlsSoundboardOpen = () => <Call people={SHARE_PEOPLE} soundboard boardOpen />;
ControlsSoundboardOpen.meta = { viewports: ['tablet', 'desktop'] };
export const ControlsSoundboardOpenLight = () => <Call mode="light" people={SHARE_PEOPLE} soundboard boardOpen />;
ControlsSoundboardOpenLight.meta = { viewports: ['desktop'] };

/** The cog after the soundboard, on a wider layout. */
export const ControlsVoiceSettings = () => <Call people={SHARE_PEOPLE} soundboard voiceSettings />;
ControlsVoiceSettings.meta = { viewports: ['tablet', 'desktop'] };
export const ControlsVoiceSettingsLight = () => (
  <Call mode="light" people={SHARE_PEOPLE} soundboard voiceSettings />
);
ControlsVoiceSettingsLight.meta = { viewports: ['desktop'] };

/** Voice settings open above its cog: the pickers, the meter and the way to the classic settings. */
export const ControlsVoiceSettingsOpen = () => <Call people={SHARE_PEOPLE} soundboard settingsOpen />;
ControlsVoiceSettingsOpen.meta = { viewports: ['tablet', 'desktop'] };
export const ControlsVoiceSettingsOpenLight = () => (
  <Call mode="light" people={SHARE_PEOPLE} soundboard settingsOpen />
);
ControlsVoiceSettingsOpenLight.meta = { viewports: ['desktop'] };

const MORE: readonly RoomMoreAction[] = [
  {
    id: 'share',
    label: 'Share your screen',
    icon: 'ScreenShare',
    onSelect: noop,
  },
  { id: 'soundboard', label: 'Soundboard', icon: 'Music', onSelect: noop },
  { id: 'voice-settings', label: 'Voice settings', icon: 'Settings', onSelect: noop },
];

/** Your share is recorded for replay: Capture replay beside Share. */
export const ControlsCapture = () => <Call people={SHARE_PEOPLE} share capture soundboard />;
export const ControlsCapturePhoneMore = () => (
  <Call people={SHARE_PEOPLE} share capture more={[{ id: 'capture', label: 'Capture replay', icon: 'ImagePlay', onSelect: noop }, ...MORE]} moreOpen />
);
ControlsCapturePhoneMore.meta = { viewports: ['phone'] };

/** On a phone: Mic, Deafen, camera, More and Leave, five 48 px controls (More closed). */
export const CallPhoneControls = () => <Call people={SHARE_PEOPLE} more={MORE} />;
CallPhoneControls.meta = { viewports: ['phone'] };

/** The phone More Sheet: the actions that do not fit (Share, Soundboard, Voice settings). */
export const CallPhoneMore = () => <Call people={SHARE_PEOPLE} more={MORE} moreOpen />;
CallPhoneMore.meta = { viewports: ['phone'] };
export const CallPhoneMoreLight = () => <Call mode="light" people={SHARE_PEOPLE} more={MORE} moreOpen />;
CallPhoneMoreLight.meta = { viewports: ['phone'] };

PreJoinLongName.meta = { viewports: ['phone', 'desktop'] };
