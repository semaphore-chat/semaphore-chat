/**
 * The chat composer in a 1:1 DM with someone the reader blocked (#1259): the notice with Unblock takes the field's
 * place, Unblock calls the server and the field comes back once the block read refetches, a reply open when the
 * block lands is cancelled, and a group DM keeps its composer.
 */
import { createRef } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../../msw/server';
import { KitProvider } from '../../../kit';
import { ToastRegion } from '../../../kit/display/ToastRegion';
import { FileCacheProvider } from '../../../contexts/AvatarCacheContext';
import { ChatComposer } from '../../../shell/lounge/screens/chat/ChatComposer';
import { clearComposerDrafts } from '../../../hooks/useComposerDraft';
import { createMessage, renderWithProviders } from '../../test-utils';
import type { Message } from '../../../types/message.type';
import type { UserEntity } from '../../../api-client/types.gen';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../../hooks/useCurrentUser', () => ({ useCurrentUser: () => ({ user: { id: 'me', username: 'alexk' } }) }));
vi.mock('../../../hooks/useMessageFileUpload', () => ({ useMessageFileUpload: () => ({ handleSendMessage: vi.fn() }) }));
vi.mock('../../../hooks/useComposerAvailability', () => ({ useComposerAvailability: () => ({ state: 'ok', canAttach: true }) }));
vi.mock('../../../hooks/useTypingEmitter', () => ({ useTypingEmitter: () => ({ handleKeyPress: vi.fn(), sendTypingStop: vi.fn() }) }));
vi.mock('../../../data/touchFirst', () => ({ useTouchFirst: () => false }));
vi.mock('../../../utils/logger', () => ({
  logger: { error: vi.fn(), warn: vi.fn(), info: vi.fn(), debug: vi.fn(), log: vi.fn(), dev: vi.fn() },
}));

const API = 'http://localhost:3000/api';
const AT = '2026-01-01T00:00:00.000Z';
const member = (id: string) => ({ id: `m-${id}`, userId: id, joinedAt: AT, user: { id, username: id, displayName: null, avatarUrl: null } });
const GROUPS: Record<string, object> = {
  'dm-1': { id: 'dm-1', isGroup: false, name: null, createdAt: AT, members: [member('me'), member('u-troll')], lastMessage: null },
  'dm-g': { id: 'dm-g', isGroup: true, name: null, createdAt: AT, members: [member('me'), member('u-troll'), member('u-aiko')], lastMessage: null },
};

let blocked: Set<string>;
let unblocks: string[];

beforeEach(() => {
  clearComposerDrafts();
  blocked = new Set(['u-troll']);
  unblocks = [];
  server.use(
    http.get(`${API}/users/u-troll`, () =>
      HttpResponse.json<UserEntity>({ id: 'u-troll', username: 'troll', displayName: null, role: 'USER', avatarUrl: null, bannerUrl: null, lastSeen: null, bio: null, status: null }),
    ),
    http.get(`${API}/direct-messages/:id`, ({ params }) => HttpResponse.json(GROUPS[String(params.id)])),
    http.get(`${API}/users/blocked/:userId`, ({ params }) => HttpResponse.json({ blocked: blocked.has(String(params.userId)) })),
    http.get(`${API}/users/blocked`, () => HttpResponse.json([])),
    http.get(`${API}/friends`, () => HttpResponse.json([])),
    http.get(`${API}/friends/requests`, () => HttpResponse.json({ sent: [], received: [] })),
    http.get(`${API}/instance/settings/public`, () => HttpResponse.json({ name: 'moss.social', gifSearchEnabled: false })),
    http.delete(`${API}/users/block/:userId`, ({ params }) => {
      unblocks.push(String(params.userId));
      blocked.delete(String(params.userId));
      return HttpResponse.json({});
    }),
  );
});

function setup(dmGroupId: string, replyTo: Message | null = null) {
  const onCancelReply = vi.fn();
  const view = renderWithProviders(
    <FileCacheProvider>
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <ChatComposer
          target={{ kind: 'dm', dmGroupId }}
          me="me"
          inputRef={createRef<HTMLTextAreaElement>()}
          replyTo={replyTo}
          onCancelReply={onCancelReply}
        />
        <ToastRegion />
      </KitProvider>
    </FileCacheProvider>,
  );
  return { ...view, onCancelReply };
}

describe('ChatComposer in a DM with someone the reader blocked', () => {
  it('shows the notice in place of the field; Unblock unblocks them and the field comes back', async () => {
    const { user } = setup('dm-1');
    expect(await screen.findByText("You can't send messages to a user you blocked.")).toBeInTheDocument();
    expect(screen.queryByRole('textbox')).toBeNull();

    await user.click(screen.getByRole('button', { name: 'Unblock' }));

    await waitFor(() => expect(unblocks).toEqual(['u-troll']));
    expect(await screen.findByRole('textbox', { name: 'Message' })).toBeInTheDocument();
    expect(screen.queryByText("You can't send messages to a user you blocked.")).toBeNull();
  });

  it('Unblock stays busy until the block read refetches, so a second press does not unblock twice', async () => {
    let reads = 0;
    // The frontend's lib target has no Promise.withResolvers.
    let release!: () => void;
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    server.use(
      http.get(`${API}/users/blocked/:userId`, async ({ params }) => {
        reads += 1;
        if (reads > 1) await held;
        return HttpResponse.json({ blocked: blocked.has(String(params.userId)) });
      }),
    );
    const { user } = setup('dm-1');
    await screen.findByText("You can't send messages to a user you blocked.");
    const unblockButton = screen.getByRole('button', { name: 'Unblock' });

    await user.click(unblockButton);
    await waitFor(() => expect(unblocks).toEqual(['u-troll']));
    // The block read has been asked again but has not answered: the notice and its button stay.
    await waitFor(() => expect(reads).toBeGreaterThan(1));
    expect(unblockButton).toHaveAttribute('aria-busy', 'true');
    expect(unblockButton).toHaveAttribute('aria-disabled', 'true');

    await user.click(unblockButton);
    expect(unblocks).toEqual(['u-troll']);

    release();
    expect(await screen.findByRole('textbox', { name: 'Message' })).toBeInTheDocument();
  });

  it('blocking them again after an Unblock shows a usable Unblock', async () => {
    const { user, queryClient } = setup('dm-1');
    await screen.findByText("You can't send messages to a user you blocked.");
    await user.click(screen.getByRole('button', { name: 'Unblock' }));
    await screen.findByRole('textbox', { name: 'Message' });

    blocked.add('u-troll');
    await queryClient.invalidateQueries();
    const again = await screen.findByRole('button', { name: 'Unblock' });
    expect(again).not.toHaveAttribute('aria-busy', 'true');

    await user.click(again);
    await waitFor(() => expect(unblocks).toEqual(['u-troll', 'u-troll']));
  });

  it('the field comes back after Unblock with focus in it', async () => {
    const { user } = setup('dm-1');
    await screen.findByText("You can't send messages to a user you blocked.");
    await user.click(screen.getByRole('button', { name: 'Unblock' }));

    const field = await screen.findByRole('textbox', { name: 'Message' });
    await waitFor(() => expect(field).toHaveFocus());
  });

  it('a failed Unblock says exactly so and leaves the button usable again', async () => {
    server.use(http.delete(`${API}/users/block/:userId`, () => HttpResponse.json({}, { status: 500 })));
    const { user } = setup('dm-1');
    await screen.findByText("You can't send messages to a user you blocked.");
    const unblockButton = screen.getByRole('button', { name: 'Unblock' });

    await user.click(unblockButton);

    expect(
      await within(screen.getByRole('region', { name: 'Notifications' })).findByText("Couldn't unblock. Try again."),
    ).toBeInTheDocument();
    expect(screen.getByText("You can't send messages to a user you blocked.")).toBeInTheDocument();
    expect(unblockButton).not.toHaveAttribute('aria-busy');
    expect(unblockButton).not.toHaveAttribute('aria-disabled');
  });

  it('cancels a reply that was open when the block landed', async () => {
    const { onCancelReply } = setup('dm-1', createMessage({ id: 'msg-1', authorId: 'u-troll', directMessageGroupId: 'dm-1' }));
    await screen.findByText("You can't send messages to a user you blocked.");
    await waitFor(() => expect(onCancelReply).toHaveBeenCalled());
  });

  it('a group DM keeps its composer, whoever is blocked', async () => {
    setup('dm-g');
    expect(await screen.findByRole('textbox', { name: 'Message' })).toBeInTheDocument();
    expect(screen.queryByText("You can't send messages to a user you blocked.")).toBeNull();
  });
});
