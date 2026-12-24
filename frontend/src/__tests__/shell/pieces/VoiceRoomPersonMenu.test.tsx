/**
 * The people listed under a voice room get the voice user menu: from a click, a right-click and the keyboard; in a room
 * you are not in it has profile, volume and moderation but no server mute, and its actions open the dialogs.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { http, HttpResponse } from 'msw';
import { server } from '../../msw/server';
import { renderWithProviders } from '../../test-utils';
import { KitProvider } from '../../../kit';
import { ModerationHost } from '../../../shell/lounge/pieces/moderation/ModerationHost';
import { VoiceRoomCardConnected } from '../../../shell/lounge/pieces/community/VoiceRoomCard';
import type { Channel } from '../../../types/channel.type';
import { mockViewport, WIDTH } from '../../kit/layout/matchMedia';
import type { CommunityResponseDto } from '../../../api-client/types.gen';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../../hooks/useAuthenticatedImage', () => ({ useAuthenticatedImage: () => ({ blobUrl: null }) }));
const room = vi.hoisted(() => ({ left: false, youAreHere: false }));
vi.mock('../../../data/voiceRoom', () => ({
  useVoiceRoomPeople: () => ({
    people: room.left ? [] : [{ id: 'u-bo', name: 'bo', avatarFileId: null, serverMuted: false, deafened: false }],
    speaking: new Set(),
    youAreHere: room.youAreHere,
  }),
  useJoinVoiceRoom: () => vi.fn(),
}));
vi.mock('../../../data/roomMarks', () => ({ useRoomMarks: () => new Map() }));
vi.mock('../../../data/voiceJoin', () => ({ usePendingVoiceJoin: () => null, getPendingVoiceJoin: () => null }));
vi.mock('../../../hooks/useChannelPermissions', () => ({ useChannelPermissions: () => ({ can: () => true }) }));
vi.mock('../../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({ state: { isConnecting: false, currentChannelId: null }, actions: {} }),
}));
vi.mock('../../../data/participantVolume', () => ({
  useParticipantVolume: () => ({ percent: 100, muted: false, setPercent: vi.fn(), toggleMuted: vi.fn(), hasTrack: false }),
}));
vi.mock('../../../data/soundboard', () => ({ useSoundboardMute: () => ({ muted: false, toggle: vi.fn() }) }));
vi.mock('../../../data/voiceUserMenu', () => ({
  // What the hook says of your own call: the card must not offer it for another room.
  useVoiceUserMenu: () => ({ isLocal: false, canServerMute: true, serverMuted: false, muteFailed: false, toggleServerMute: vi.fn(), removeFromCall: vi.fn(), openProfile: vi.fn() }),
}));

const API = 'http://localhost:3000/api';
const AT = '2026-01-01T00:00:00.000Z';
const role = (position: number, actions: string[]) => ({ id: `r-${position}`, name: 'r', position, isDefault: false, actions, createdAt: AT });
let actions: string[];

beforeEach(() => {
  room.left = false;
  room.youAreHere = false;
  actions = ['KICK_USER', 'TIMEOUT_USER', 'BAN_USER'];
  mockViewport(WIDTH.wide);
  server.use(
    http.get(`${API}/community/c-1`, () =>
      HttpResponse.json<CommunityResponseDto>({ id: 'c-1', name: 'Couch Co-op', description: null, avatar: null, banner: null, createdAt: '2025-01-01T00:00:00Z' }),
    ),
    http.get(`${API}/users/profile`, () => HttpResponse.json({ id: 'me', username: 'mel', role: 'USER' })),
    http.get(`${API}/roles/my/community/c-1`, () => HttpResponse.json({ roles: [role(1, actions)] })),
    http.get(`${API}/membership/community/c-1/user/u-bo`, () => HttpResponse.json({ userId: 'u-bo', roles: [role(100, [])] })),
    http.get(`${API}/users/u-bo`, () => HttpResponse.json({ id: 'u-bo', username: 'bo', role: 'USER' })),
    http.get(`${API}/moderation/timeout-status/c-1/u-bo`, () => HttpResponse.json({ isTimedOut: false })),
  );
});

function renderCard() {
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <ModerationHost>
        <VoiceRoomCardConnected room={{ id: 'ch-1', name: 'Lounge', type: 'VOICE' } as Channel} communityId="c-1" />
      </ModerationHost>
    </KitProvider>,
  );
}

const person = () => screen.getByRole('button', { name: 'Options for bo' });

describe('a person listed under a voice room you are not in', () => {
  it('a click opens their menu: volume, profile and moderation, no server mute; Kick opens the dialog', async () => {
    const { user } = renderCard();
    await user.click(person());
    const menu = await screen.findByRole('dialog', { name: 'Options for bo' });
    expect(within(menu).getByRole('slider', { name: 'User volume' })).toBeInTheDocument();
    expect(within(menu).getByRole('button', { name: 'View profile' })).toBeInTheDocument();
    await waitFor(() => expect(within(menu).getByRole('button', { name: 'Kick' })).toBeInTheDocument());
    expect(within(menu).getByRole('button', { name: 'Time out' })).toBeInTheDocument();
    expect(within(menu).getByRole('button', { name: 'Ban' })).toBeInTheDocument();
    expect(within(menu).queryByRole('button', { name: 'Server mute' })).toBeNull();
    await user.click(within(menu).getByRole('button', { name: 'Kick' }));
    expect(await screen.findByRole('dialog', { name: 'Kick bo' })).toBeInTheDocument();
  });

  it('a right-click and Shift+F10 open it too', async () => {
    const { user } = renderCard();
    await user.pointer({ keys: '[MouseRight]', target: person() });
    expect(await screen.findByRole('dialog', { name: 'Options for bo' })).toBeInTheDocument();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Options for bo' })).toBeNull());
    person().focus();
    await user.keyboard('{Shift>}{F10}{/Shift}');
    expect(await screen.findByRole('dialog', { name: 'Options for bo' })).toBeInTheDocument();
  });

  it('the menu and its confirm close when they leave the room', async () => {
    room.youAreHere = true;
    const card = () => (
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <ModerationHost>
          <VoiceRoomCardConnected room={{ id: 'ch-1', name: 'Lounge', type: 'VOICE' } as Channel} communityId="c-1" />
        </ModerationHost>
      </KitProvider>
    );
    const { user, rerender } = renderWithProviders(card());
    await user.click(person());
    const menu = await screen.findByRole('dialog', { name: 'Options for bo' });
    await user.click(within(menu).getByRole('button', { name: 'Remove from call' }));
    await screen.findByRole('dialog', { name: 'Remove bo from the call?' });
    room.left = true;
    rerender(card());
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Remove bo from the call?' })).toBeNull());
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Options for bo' })).toBeNull());
    // Back again: the menu does not come back by itself.
    room.left = false;
    rerender(card());
    expect(screen.queryByRole('dialog', { name: 'Options for bo' })).toBeNull();
  });

  it('without moderation permissions there is none', async () => {
    actions = [];
    const { user } = renderCard();
    await user.click(person());
    const menu = await screen.findByRole('dialog', { name: 'Options for bo' });
    await waitFor(() => expect(within(menu).queryByRole('button', { name: 'Checking permissions…' })).toBeNull());
    expect(within(menu).queryByRole('button', { name: 'Kick' })).toBeNull();
    expect(within(menu).queryByRole('button', { name: 'Ban' })).toBeNull();
  });
});

describe('the listed person’s menu and the community it was opened in', () => {
  it('keeps its community, and closes when the route changes', async () => {
    let go: (community: string) => void = () => undefined;
    let navigateTo: (path: string) => void = () => undefined;
    function Frame() {
      const [community, setCommunity] = useState('c-1');
      const navigate = useNavigate();
      go = setCommunity;
      navigateTo = (path) => void navigate(path);
      return <VoiceRoomCardConnected room={{ id: 'ch-1', name: 'Lounge', type: 'VOICE' } as Channel} communityId={community} />;
    }
    const { user } = renderWithProviders(
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <ModerationHost>
          <Frame />
        </ModerationHost>
      </KitProvider>,
    );
    await user.click(person());
    const menu = await screen.findByRole('dialog', { name: 'Options for bo' });
    await within(menu).findByRole('button', { name: 'Kick' });
    act(() => go('c-2'));
    expect(within(menu).getByRole('button', { name: 'Kick' })).toBeInTheDocument();
    act(() => navigateTo('/community/c-2/channel/x'));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Options for bo' })).toBeNull());
  });
});
