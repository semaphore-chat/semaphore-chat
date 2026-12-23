/**
 * The Lounge conversation (C4 I2b), `shell/lounge/screens/DmConversationScreen`: the real screen in the real frame on
 * the Inbox mock-up's people (`fixtures/loungeInboxHandlers`), at phone, tablet and desktop widths. The inbox is the
 * left island with the open conversation's row current; the chat is the channel chat's pieces on a DM target; the
 * right island is the other person's profile (a 1:1) or the group's members, a Sheet on a phone.
 *
 * States: a 1:1 with day, unread and reply separators and a picture, light, a group, long names (the header and the
 * rows cut with an ellipsis), loading, and a failed load with Try again. The conversation's call (C4 V3): who is in
 * it (Join call), its ring, your own call coming back, a join moving you from another call, and the header's call
 * buttons while it joins. In the call (C4 V3d): the call inline at the top (split, full on a phone), full size,
 * hidden ("Show the call" in the header), a group's absent members ringing or declined, a focused share, light.
 * Blocked (#1259): a 1:1 with someone you blocked (the composer's notice with Unblock, the call buttons off), Unblock
 * under way, and a send the server refused because they blocked you (the failed row says only that it was not
 * delivered).
 */
import { useEffect, useRef, useState, type JSX, type ReactNode } from 'react';
import type { Room } from 'livekit-client';
import { http, HttpResponse, delay, type HttpHandler } from 'msw';
import { useNavigate } from 'react-router-dom';
import { IncomingCallProvider, useIncomingCall } from '../../contexts/IncomingCallContext';
import { VoiceSessionType, type VoiceState } from '../../contexts/VoiceContext';
import { dmPlaceKey } from '../../data/callPlace';
import { setRecoveryPending } from '../../data/voiceRecovery';
import { declineDmCallRing, resetDmCallRings, startDmCallRing } from '../../data/dmCallRing';
import { RoomContext } from '../../contexts/RoomContextDef';
import { SpeakingProvider } from '../../contexts/SpeakingContext';
import { createMediaRoom, dmVoiceState, type VoicePersona } from '../fixtures/edge/voice';
import type { ScenarioUser } from '../fixtures/types';
import { DM_CONVERSATION_PATH, LOUNGE_ROUTES } from '../../shell/loungeRoutes';
import { LoungeFrame } from '../../shell/lounge/frame/LoungeFrame';
import type { ModeName } from '../../theme/derive/derivePalette';
import { defineComponent } from '../fixtures/componentStory';
import { KitFrameStage } from '../fixtures/kitStory';
import { bigCommunityScenario } from '../fixtures/scenarios';
import { loungeBulkPresence, loungeCommunityHandlers } from '../fixtures/loungeCommunityHandlers';
import { loungeInboxHandlers } from '../fixtures/loungeInbox';
import { useInjectOptimisticMessages } from '../fixtures/edge/chat';
import { describeSendFailure, SendFailedError } from '../../utils/sendAck';
import { ErrorCode } from '@semaphore-chat/shared';

const route = LOUNGE_ROUTES.find((candidate) => candidate.path === DM_CONVERSATION_PATH)!;

const AT = '2026-01-01T00:00:00.000Z';
const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();

const PEOPLE: Record<string, { username: string; displayName: string | null }> = {
  me: { username: 'alexk', displayName: null },
  'u-gracie': { username: 'gracie', displayName: null },
  'u-dropbear': { username: 'dropbear', displayName: null },
  'u-pri': { username: 'pri', displayName: 'Priscilla Featherstonehaugh-Cholmondeley' },
};

const member = (id: string) => ({ id: `m-${id}`, userId: id, joinedAt: AT, user: { id, avatarUrl: null, status: null, ...PEOPLE[id] } });

const GROUPS: Record<string, unknown> = {
  'dm-gracie': { id: 'dm-gracie', isGroup: false, name: null, createdAt: AT, members: [member('me'), member('u-gracie')], lastMessage: null },
  'dm-squad': {
    id: 'dm-squad',
    isGroup: true,
    name: null,
    createdAt: AT,
    members: [member('me'), member('u-dropbear'), member('u-pri')],
    lastMessage: null,
  },
  'dm-long': {
    id: 'dm-long',
    isGroup: true,
    name: 'The Friday night LAN organisers and snack logistics committee',
    createdAt: AT,
    members: [member('me'), member('u-gracie'), member('u-dropbear'), member('u-pri')],
    lastMessage: null,
  },
};

const span = (text: string) => ({ type: 'PLAINTEXT', text });
let seq = 0;
const message = (dmGroupId: string, authorId: string, sentAt: string, text: string, extra: Record<string, unknown> = {}) => ({
  id: `dm-m-${++seq}`,
  channelId: null,
  directMessageGroupId: dmGroupId,
  authorId,
  spans: [span(text)],
  attachments: [],
  reactions: [],
  sentAt,
  editedAt: null,
  deletedAt: null,
  pendingAttachments: 0,
  linkPreviews: null,
  replyCount: 0,
  lastReplyAt: null,
  pinned: false,
  pinnedAt: null,
  pinnedBy: null,
  parentMessageId: null,
  replyToId: null,
  replyTo: null,
  webhook: null,
  ...extra,
});

const PICTURE_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 9"><rect width="16" height="9" fill="#6FB1F5"/><circle cx="8" cy="4.5" r="2.5" fill="#121214"/></svg>';

const GRACIE_MESSAGES = [
  message('dm-gracie', 'u-gracie', ago(180), 'bringing the good snacks friday'),
  message('dm-gracie', 'me', ago(150), 'the good ones?'),
  message('dm-gracie', 'u-gracie', ago(90), 'obviously. the ones with the chocolate'),
  message('dm-gracie', 'u-gracie', ago(60), 'here is the plan', {
    attachments: [{ id: 'f-plan', filename: 'friday-plan.png', fileType: 'IMAGE', mimeType: 'image/png', size: 320_000, width: 1600, height: 900 }],
  }),
  message('dm-gracie', 'me', ago(45), 'perfect, see you at eight'),
  message('dm-gracie', 'u-gracie', ago(4), 'oh and bring the controller with the good sticks', {
    replyToId: 'dm-m-5',
    replyTo: { id: 'dm-m-5', authorId: 'me', sentAt: ago(45), deletedAt: null, spans: [span('perfect, see you at eight')] },
  }),
];

const SQUAD_MESSAGES = [
  message('dm-squad', 'u-dropbear', ago(60), 'squad up in 10'),
  message('dm-squad', 'u-pri', ago(55), 'loading into the lobby now'),
  message('dm-squad', 'me', ago(50), 'one minute'),
  message('dm-squad', 'u-dropbear', ago(6), 'that run was cursed, same time tomorrow?'),
];

const LONG_MESSAGES = [
  message('dm-long', 'u-pri', ago(30), 'the room with the big table is booked for eight, and I have the projector keys'),
  message('dm-long', 'u-gracie', ago(25), 'I will bring the extension lead and the good speakers'),
  message('dm-long', 'u-dropbear', ago(3), 'I can be there for seven to help set up, but I have to leave by eleven'),
];

const dmHandlers: HttpHandler[] = [
  http.get('/api/direct-messages/:id', ({ params }) => {
    const group = GROUPS[String(params.id)];
    return group === undefined ? HttpResponse.json({ message: 'not found' }, { status: 404 }) : HttpResponse.json(group);
  }),
  http.get('/api/messages/group/:groupId', ({ params }) => {
    const id = String(params.groupId);
    const messages = id === 'dm-gracie' ? GRACIE_MESSAGES : id === 'dm-squad' ? SQUAD_MESSAGES : id === 'dm-long' ? LONG_MESSAGES : [];
    return HttpResponse.json({ messages: [...messages].reverse(), continuationToken: undefined });
  }),
  http.get('/api/users/:id', ({ params }) => {
    if (params.id === 'profile') return undefined;
    const person = PEOPLE[String(params.id)];
    return person ? HttpResponse.json({ id: params.id, avatarUrl: null, ...person }) : HttpResponse.json({}, { status: 404 });
  }),
  // Nobody is blocked unless a story says so.
  http.get('/api/users/blocked/:userId', () => HttpResponse.json({ blocked: false })),
  http.get('/api/file/:id/thumbnail', () => new HttpResponse(PICTURE_SVG, { headers: { 'Content-Type': 'image/svg+xml' } })),
];

/** The conversation's call as this screen sees it: who is in it, its ring, or your own call coming back. */
interface CallStory {
  /** People already in this conversation's call (the server's presence). */
  inCall?: string[];
  /** The ring for this conversation. */
  ring?: { dmGroupId: string; callerName: string };
  /** Your saved call for this conversation is being recovered. */
  recovering?: boolean;
  voiceState?: Partial<VoiceState>;
  /** You are in this conversation's call: its LiveKit room (a fake). */
  room?: Room;
  /** The call rings its absent members (`DM_VOICE_CALL_STARTED`), less these, who declined. */
  ringing?: { declined?: string[] };
  /** A button of the inline call to press once it shows (its size: "Hide the call", "Make the call full size"). */
  press?: string;
  /** Something else the story mounts inside the frame (a driver that injects rows). */
  extra?: ReactNode;
}

/** The server's DM voice presence, which `useCallPeople` reads while you are not in the call. */
const presenceOf = (dmGroupId: string, userIds: readonly string[]): HttpHandler =>
  http.get('/api/dm-groups/:dmGroupId/voice-presence', () =>
    HttpResponse.json({
      dmGroupId,
      users: userIds.map((id) => ({
        id,
        ...(PEOPLE[id] ?? { username: id, displayName: null }),
        avatarUrl: null,
        joinedAt: AT,
        isDeafened: false,
        isServerMuted: false,
      })),
      count: userIds.length,
    }),
  );

/** The ring a socket event would bring: the provider's prompt for this conversation. */
function Ringing({ dmGroupId, callerName }: { dmGroupId: string; callerName: string }): JSX.Element {
  const { showIncomingCall } = useIncomingCall();
  useEffect(() => {
    showIncomingCall({ dmGroupId, dmGroupName: callerName, callerName, callerAvatar: null, startedAt: Date.now() });
  }, [dmGroupId, callerName, showIncomingCall]);
  return <></>;
}

/** The saved connection's recovery, which only the recovery hook writes in the app. */
function Recovering({ dmGroupId }: { dmGroupId: string }): JSX.Element {
  useEffect(() => {
    setRecoveryPending(dmPlaceKey(dmGroupId));
    return () => setRecoveryPending(null);
  }, [dmGroupId]);
  return <></>;
}

/** The ring a call-started event would bring for the call's absent members, and the declines after it. */
function Ring({ dmGroupId, declined = [] }: { dmGroupId: string; declined?: string[] }): JSX.Element {
  useEffect(() => {
    startDmCallRing(dmGroupId);
    for (const id of declined) declineDmCallRing(dmGroupId, id);
    return () => resetDmCallRings();
  }, [dmGroupId, declined]);
  return <></>;
}

/** Presses a button (by its aria-label or its text) once it shows: a size the inline call starts at only on a press. */
function Press({ label }: { label: string }): JSX.Element {
  useEffect(() => {
    let frames = 0;
    let handle = 0;
    const look = () => {
      const button =
        document.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`) ??
        Array.from(document.querySelectorAll<HTMLButtonElement>('button')).find((b) => b.textContent?.trim() === label);
      if (button) {
        button.click();
        return;
      }
      // Bounded: the call shows within a few frames of the screen's first render, or the story shows it unpressed.
      if (++frames < 300) handle = requestAnimationFrame(look);
    };
    handle = requestAnimationFrame(look);
    return () => cancelAnimationFrame(handle);
  }, [label]);
  return <></>;
}

/** In the call: the fake room and the speaking state the stage reads. */
function InRoom({ room, children }: { room: Room | undefined; children: ReactNode }): JSX.Element {
  if (room === undefined) return <>{children}</>;
  return (
    <RoomContext.Provider value={{ room, setRoom: () => {}, getRoom: () => room }}>
      <SpeakingProvider>{children}</SpeakingProvider>
    </RoomContext.Provider>
  );
}

/** The story's router on the conversation's path (so the inbox marks its row current), then the frame. */
function Frame({ mode, dmGroupId, call }: { mode: ModeName; dmGroupId: string; call: CallStory }): JSX.Element {
  const navigate = useNavigate();
  const [ready, setReady] = useState(false);
  useEffect(() => {
    navigate(`/direct-messages/${dmGroupId}`, { replace: true });
    setReady(true);
  }, [dmGroupId, navigate]);
  return ready ? <FrameOnly mode={mode} dmGroupId={dmGroupId} call={call} /> : <></>;
}

function FrameOnly({ mode, dmGroupId, call }: { mode: ModeName; dmGroupId: string; call: CallStory }): JSX.Element {
  const root = useRef<HTMLDivElement>(null);
  return (
    <KitFrameStage mode={mode}>
      <InRoom room={call.room}>
        <IncomingCallProvider>
          {call.ring && <Ringing {...call.ring} />}
          {call.recovering && <Recovering dmGroupId={dmGroupId} />}
          {call.ringing && <Ring dmGroupId={dmGroupId} {...(call.ringing.declined ? { declined: call.ringing.declined } : {})} />}
          {call.press !== undefined && <Press label={call.press} />}
          {call.extra}
          <div ref={root} style={{ display: 'contents' }}>
            <LoungeFrame choice={{ kind: 'lounge', route, params: { dmGroupId } }} rootRef={root} />
          </div>
        </IncomingCallProvider>
      </InRoom>
    </KitFrameStage>
  );
}

const story = (dmGroupId: string, mode: ModeName = 'dark', extra: HttpHandler[] = [], call: CallStory = {}) =>
  defineComponent(bigCommunityScenario, () => <Frame mode={mode} dmGroupId={dmGroupId} call={call} />, {
    maxWidth: false,
    ...(call.voiceState ? { voiceState: call.voiceState } : {}),
    // First match wins: the story's own, then the conversation's, then the inbox's and the community's.
    extraHandlers: [
      ...(call.inCall ? [presenceOf(dmGroupId, call.inCall)] : []),
      ...extra,
      ...dmHandlers,
      ...loungeInboxHandlers,
      ...loungeCommunityHandlers,
    ],
  });

/** A 1:1: the other person's profile in the right island, the day and unread separators, a reply and a picture. */
export const Phone = story('dm-gracie');

/** gracie is idle: the away dot in the header and the right island, "Idle" under her name. */
export const PartnerIdle = story('dm-gracie', 'dark', [loungeBulkPresence(['u-gracie'])]);

/** A group with two idle members: the away dot in the members island. */
export const GroupIdle = story('dm-squad', 'dark', [loungeBulkPresence(['u-dropbear', 'u-pri'])]);

/** The same, light. */
export const PhoneLight = story('dm-gracie', 'light');

/** A group: its compact name and member count in the header, its members in the right island. */
export const Group = story('dm-squad');

/** Long names: the header and every row cut with an ellipsis. */
export const LongNames = story('dm-long');

/** gracie is in this conversation's call: the header reads Join call and the prompt says who is in it. */
export const JoinCall = story('dm-gracie', 'dark', [], { inCall: ['u-gracie'] });

/** gracie is calling this conversation: Join and Decline in the prompt. */
export const CallRinging = story('dm-gracie', 'dark', [], {
  ring: { dmGroupId: 'dm-gracie', callerName: 'gracie' },
});

/** Your own call for this conversation came back after a reload: "Rejoining…", nothing to press. */
export const CallRejoining = story('dm-gracie', 'dark', [], { recovering: true });

/** gracie's call is there to join while you are in another (the prompt says Join moves you), and the header's
 *  buttons stay enabled. */
export const CallElsewhere = story('dm-gracie', 'dark', [], {
  inCall: ['u-gracie'],
  voiceState: {
    isConnected: true,
    contextType: VoiceSessionType.Dm,
    currentDmGroupId: 'dm-squad',
    dmGroupName: 'Squad',
  },
});

/** A long group name with a long-named member in the call: the header, its call buttons and the prompt cut with an
 *  ellipsis instead of overflowing. */
export const LongNamesCall = story('dm-long', 'dark', [], { inCall: ['u-pri', 'u-gracie', 'u-dropbear'] });

/** The ring, light. */
export const CallRingingLight = story('dm-gracie', 'light', [], {
  ring: { dmGroupId: 'dm-gracie', callerName: 'gracie' },
});

/** A join for this conversation is running: the call is inline already, its controls saying "Joining…". */
export const CallJoining = story('dm-gracie', 'dark', [], {
  voiceState: { isConnecting: true, connectingDmGroupId: 'dm-gracie' },
});

/** Still loading the messages: skeleton rows under the known header. */
export const Loading = story(
  'dm-gracie',
  'dark',
  [
    http.get('/api/messages/group/:groupId', async () => {
      await delay('infinite');
      return HttpResponse.json({ messages: [] });
    }),
  ],
);

/** The messages failed to load: Try again. */
export const LoadError = story(
  'dm-squad',
  'dark',
  [http.get('/api/messages/group/:groupId', () => HttpResponse.json({ statusCode: 500, message: 'nope' }, { status: 500 }))],
);

// --- in the call (C4 V3d) ------------------------------------------------------------------------------------------

const persona = (id: string, extra: Omit<VoicePersona, 'user'> = {}): VoicePersona => ({
  user: { id, avatarUrl: null, ...PEOPLE[id] } as unknown as ScenarioUser,
  ...extra,
});

/** You and gracie in the call; gracie speaking. */
const withGracie = (): CallStory => ({
  room: createMediaRoom(persona('me'), [persona('u-gracie', { speaking: true })]),
  voiceState: dmVoiceState('dm-gracie', 'gracie'),
});

/** In the call with gracie: inline at the top, split with the chat (full size on a phone); the call's controls
 *  stand in for the call bar, and the header's call buttons make way for them. */
export const InCall = story('dm-gracie', 'dark', [], withGracie());

/** The same, light. */
export const InCallLight = story('dm-gracie', 'light', [], withGracie());

/** Made full size: the call fills the pane under the header; "Show the call with the chat" goes back. */
export const InCallFull = story('dm-gracie', 'dark', [], { ...withGracie(), press: 'Make the call full size' });

/** Hidden: the chat alone, the header offers "Show the call", and the frame's call bar is back. */
export const InCallHidden = story('dm-gracie', 'dark', [], { ...withGracie(), press: 'Hide the call' });

/** The same, light. */
export const InCallHiddenLight = story('dm-gracie', 'light', [], { ...withGracie(), press: 'Hide the call' });

/** gracie shares her screen and you watch it: the share is the focus, the people in the strip. */
export const InCallShare = story('dm-gracie', 'dark', [], {
  room: createMediaRoom(persona('me'), [persona('u-gracie', { screen: true, speaking: true })], { screens: ['u-gracie'] }),
  voiceState: dmVoiceState('dm-gracie', 'gracie', { watchingScreenShares: new Set(['u-gracie']), watchingCameras: new Set() }),
});

/** A group call you just started: dropbear is still being called ("Calling…"), pri declined ("Not in the call"). */
export const InCallGroupRinging = story('dm-squad', 'dark', [], {
  room: createMediaRoom(persona('me'), []),
  voiceState: dmVoiceState('dm-squad', 'dropbear, pri'),
  ringing: { declined: ['u-pri'] },
});

/** The same, light. */
export const InCallGroupRingingLight = story('dm-squad', 'light', [], {
  room: createMediaRoom(persona('me'), []),
  voiceState: dmVoiceState('dm-squad', 'dropbear, pri'),
  ringing: { declined: ['u-pri'] },
});

/** A group call after the ring: the members not in it read "Not in the call"; dropbear is here. */
export const InCallGroupAbsent = story('dm-squad', 'dark', [], {
  room: createMediaRoom(persona('me'), [persona('u-dropbear')]),
  voiceState: dmVoiceState('dm-squad', 'dropbear, pri'),
});

// --- blocked (#1259) -----------------------------------------------------------------------------------------------

/** You blocked gracie: the block read says so; Unblock answers once the button was pressed (or never, `hold`). */
const blockedHandlers = ({ hold = false }: { hold?: boolean } = {}): HttpHandler[] => {
  let blocked = true;
  return [
    http.get('/api/users/blocked/:userId', () => HttpResponse.json({ blocked })),
    http.delete('/api/users/block/:userId', async () => {
      if (hold) await delay('infinite');
      blocked = false;
      return new HttpResponse(null, { status: 204 });
    }),
  ];
};

/** A 1:1 with someone you blocked: the composer gives way to the notice with Unblock, and the call buttons are off. */
export const Blocked = story('dm-gracie', 'dark', blockedHandlers());

/** The same, light. */
export const BlockedLight = story('dm-gracie', 'light', blockedHandlers());

/** Unblock pressed, the server not answered yet: the button is busy. */
export const BlockedUnblocking = story('dm-gracie', 'dark', blockedHandlers({ hold: true }), {
  press: 'Unblock',
});

function TheyBlockedMeDriver(): JSX.Element {
  useInjectOptimisticMessages({ dmId: 'dm-gracie' }, [
    {
      text: 'see you friday?',
      status: 'failed',
      sendError: describeSendFailure(new SendFailedError(ErrorCode.DM_BLOCKED, 'You cannot message this user')),
    },
  ]);
  return <></>;
}

/** gracie blocked you: nothing says so, the composer stays, and a refused send reads "Your message could not be
 *  delivered." with Retry and Delete. */
export const TheyBlockedMe = story('dm-gracie', 'dark', [], { extra: <TheyBlockedMeDriver /> });

// --- seen by ------------------------------------------------------------------------------------------------------

/** These people have read the whole conversation. */
const readBy = (...userIds: string[]): HttpHandler =>
  http.get('/api/read-receipts/dm-peer-reads/:id', () =>
    HttpResponse.json(userIds.map((userId) => ({ userId, lastReadAt: new Date().toISOString() }))),
  );

/** The long-named group with a message of yours at the end. */
const myLongMessage = http.get('/api/messages/group/:groupId', () =>
  HttpResponse.json({
    messages: [message('dm-long', 'me', ago(1), 'see you all there'), ...[...LONG_MESSAGES].reverse()],
    continuationToken: undefined,
  }),
);

/** gracie has read your newest message: "Seen by gracie" under it (not under her replies). */
export const SeenBy = story('dm-gracie', 'dark', [readBy('u-gracie')]);

/** The same, light. */
export const SeenByLight = story('dm-gracie', 'light', [readBy('u-gracie')]);

/** A group: both names on the line. */
export const SeenByGroup = story('dm-squad', 'dark', [readBy('u-pri', 'u-dropbear')]);

/** Many readers with long names: the names are cut, the "+1" is not. */
export const SeenByMany = story('dm-long', 'dark', [myLongMessage, readBy('u-pri', 'u-gracie', 'u-dropbear')]);

/** The line pressed: everyone who has seen it. */
export const SeenByList = story('dm-long', 'dark', [myLongMessage, readBy('u-pri', 'u-gracie', 'u-dropbear')], {
  press: 'Seen by Priscilla Featherstonehaugh-Cholmondeley, gracie+1',
});

/** The same, light. */
export const SeenByListLight = story('dm-long', 'light', [myLongMessage, readBy('u-pri', 'u-gracie', 'u-dropbear')], {
  press: 'Seen by Priscilla Featherstonehaugh-Cholmondeley, gracie+1',
});
