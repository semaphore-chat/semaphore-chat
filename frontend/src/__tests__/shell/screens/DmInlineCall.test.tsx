/**
 * A DM's call inline in its conversation (C4 V3d, `DmInlineCall`): the DM's members as absent tiles ("Calling…"
 * while the ring lasts, "Not in the call" after it or after a decline), the room's controls without a soundboard,
 * the size buttons, and that the controls stand in for the frame's call bar only while the call is shown.
 *
 * Real: the kit, `RoomCall`, `RoomControls`, `stageTiles`/`absentTiles`, the ring store. Fake: the stage's people
 * and media, the call bar model, the group, the connection control.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, screen } from '@testing-library/react';
import type { VoiceRoomPeople, VoiceRoomPerson } from '../../../data/voiceRoom';
import type { CallStageExtra } from '../../../data/voiceStage';

const m = vi.hoisted(() => ({
  people: {} as unknown,
  model: null as unknown,
  extra: undefined as unknown,
  group: undefined as unknown,
  connectionThrows: false,
}));

vi.mock('../../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({
    state: {},
    actions: { leaveVoiceChannel: vi.fn(), toggleVideo: vi.fn(), toggleScreenShare: vi.fn() },
  }),
}));
vi.mock('../../../data/voiceStage', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../data/voiceStage')>();
  return {
    ...actual,
    useCallStage: (_place: unknown, extra?: CallStageExtra) => {
      m.extra = extra;
      const people = m.people as VoiceRoomPeople;
      return {
        ...actual.stageTiles({
          people,
          remote: null,
          local: { camera: null, screen: null },
          youId: 'me',
          focusId: null,
          absent: extra?.members ? actual.absentTiles(extra.members, people, 'me', extra.ringing === true, extra.declined) : [],
        }),
        people,
        watch: vi.fn(),
        stopWatchingTile: vi.fn(),
        focusId: null,
        setFocus: vi.fn(),
      };
    },
  };
});
vi.mock('../../../data/callBar', () => ({ useCallBarModel: () => m.model }));
vi.mock('../../../data/touchFirst', () => ({ useTouchFirst: () => false }));
vi.mock('../../../hooks/useLocalMediaState', () => ({
  useLocalMediaState: () => ({ isCameraEnabled: false, isScreenShareEnabled: false, isMicrophoneEnabled: true }),
}));
vi.mock('../../../hooks/useVoicePublishPermissions', () => ({
  useVoicePublishPermissions: () => ({ canVideo: true, canShare: true, canSpeak: true }),
}));
vi.mock('../../../hooks/useDmGroup', () => ({ useDmGroup: () => ({ data: m.group, error: null }) }));
vi.mock('../../../hooks/useAuthenticatedImage', () => ({ useAuthenticatedImage: () => ({ blobUrl: null }) }));
vi.mock('../../../shell/lounge/screens/room/RoomConnection', () => ({
  RoomConnection: () => {
    if (m.connectionThrows) throw new Error('the connection crashed');
    return <span>connection</span>;
  },
}));

import { AppFrame, ChatPane } from '../../../kit';
import { StageChromeContext } from '../../../shell/lounge/screen';
import { DmInlineCall } from '../../../shell/lounge/screens/room/DmInlineCall';
import { declineDmCallRing, resetDmCallRings, startDmCallRing } from '../../../data/dmCallRing';
import { fakeCallBarModel } from '../../../stories/fixtures/callBarFixtures';
import { renderWithKit } from '../../test-utils/renderWithKit';

const person = (id: string, name: string): VoiceRoomPerson => ({
  id,
  name,
  avatarFileId: null,
  deafened: false,
  serverMuted: false,
});

function peopleOf(list: VoiceRoomPerson[]): VoiceRoomPeople {
  return {
    people: list,
    users: [],
    count: list.length,
    speaking: new Set(),
    youAreHere: true,
    localIdentity: 'me',
    status: 'success',
    isLoading: false,
  } as unknown as VoiceRoomPeople;
}

const member = (id: string, username: string) => ({
  id: `m-${id}`,
  user: { id, username, displayName: null, avatarUrl: null },
});

const registered = { count: 0 };
const chrome = {
  registerCallControls: () => {
    registered.count += 1;
    return () => {
      registered.count -= 1;
    };
  },
};

function render(size: 'split' | 'full' | 'hidden' = 'split', onSize = vi.fn()) {
  const ui = (s: typeof size) => (
    <AppFrame>
      <StageChromeContext value={chrome}>
        <DmInlineCall dmGroupId="dm-g" name="Squad" size={s} onSize={onSize} joining={false} />
      </StageChromeContext>
    </AppFrame>
  );
  const view = renderWithKit(ui(size));
  return { ...view, onSize, resize: (s: typeof size) => view.rerender(ui(s)) };
}

beforeEach(() => {
  resetDmCallRings();
  registered.count = 0;
  m.connectionThrows = false;
  m.people = peopleOf([person('me', 'me'), person('u-aiko', 'aiko')]);
  m.model = fakeCallBarModel({ place: { kind: 'dm', name: 'Squad', dmGroupId: 'dm-g' }, kindLabel: 'DM Voice Call' });
  m.group = { id: 'dm-g', isGroup: true, members: [member('me', 'me'), member('u-aiko', 'aiko'), member('u-bo', 'bo'), member('u-cy', 'cy')] };
});

afterEach(() => resetDmCallRings());

describe('DmInlineCall', () => {
  it('members not in the call are absent tiles: "Not in the call" with no ring', () => {
    render();
    expect(screen.getAllByText('Not in the call')).toHaveLength(2);
    expect(screen.queryByText('Calling…')).toBeNull();
    expect(m.extra).toMatchObject({ members: [{ id: 'me' }, { id: 'u-aiko' }, { id: 'u-bo' }, { id: 'u-cy' }], ringing: false });
  });

  it('while the call rings they read "Calling…"; a decline turns that member to "Not in the call" at once', () => {
    startDmCallRing('dm-g');
    render();
    expect(screen.getAllByText('Calling…')).toHaveLength(2);
    act(() => declineDmCallRing('dm-g', 'u-bo'));
    expect(screen.getAllByText('Calling…')).toHaveLength(1);
    expect(screen.getAllByText('Not in the call')).toHaveLength(1);
  });

  it('the controls have no soundboard (a DM), and the header row has the size buttons', async () => {
    const { user, onSize } = render();
    expect(screen.getByRole('button', { name: 'Leave call' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Open soundboard' })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Make the call full size' }));
    expect(onSize).toHaveBeenLastCalledWith('full');
    await user.click(screen.getByRole('button', { name: 'Hide the call' }));
    expect(onSize).toHaveBeenLastCalledWith('hidden');
  });

  it('full size offers the split back', async () => {
    const { user, onSize } = render('full');
    await user.click(screen.getByRole('button', { name: 'Show the call with the chat' }));
    expect(onSize).toHaveBeenLastCalledWith('split');
  });

  it('its controls stand in for the call bar while shown, not while hidden', () => {
    const { resize } = render('split');
    expect(registered.count).toBe(1);
    resize('hidden');
    expect(registered.count).toBe(0);
    resize('full');
    expect(registered.count).toBe(1);
  });

  it("a crash inside the call shows a short fallback in its slot: the conversation stays, and its controls go", () => {
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const conversation = () => (
      <AppFrame>
        <StageChromeContext value={chrome}>
          <ChatPane
            list={<p>the chat</p>}
            composer={<textarea aria-label="composer" />}
            call={<DmInlineCall dmGroupId="dm-g" name="Squad" size="split" onSize={vi.fn()} joining={false} />}
          />
        </StageChromeContext>
      </AppFrame>
    );
    const { rerender } = renderWithKit(conversation());
    expect(registered.count).toBe(1);
    m.connectionThrows = true;
    rerender(conversation());
    expect(screen.getByText("The call couldn't be shown")).toBeInTheDocument();
    // The conversation around the call is untouched, and the call bar can come back.
    expect(screen.getByLabelText('composer')).toBeInTheDocument();
    expect(screen.getByText('the chat')).toBeInTheDocument();
    expect(registered.count).toBe(0);
    consoleError.mockRestore();
  });
});
