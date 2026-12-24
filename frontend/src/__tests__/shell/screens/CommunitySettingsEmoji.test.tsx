/**
 * Community settings > Custom emoji (#848 C4, M2), with the real SettingsFrame and MSW: the list with pictures, adding
 * one from a picked image (the shortcode and file checked before the upload), the server's name conflict, delete behind
 * a confirm, the empty and failing list, and the section hidden without MANAGE_EMOJIS.
 */
import React from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { Route, Routes, useLocation, useParams } from 'react-router-dom';
import { server } from '../../msw/server';
import { renderWithProviders } from '../../test-utils';
import { KitProvider } from '../../../kit';
import { ToastRegion } from '../../../kit/display/ToastRegion';
import { SettingsFrame } from '../../../shell/lounge/frame/SettingsFrame';
import { communitySettingsListScreen, communitySettingsSectionScreen } from '../../../shell/lounge/screens/CommunitySettingsScreen';
import { forgetSettingsReturn } from '../../../shell/settingsReturn';
import { forgetRouteMemory } from '../../../shell/routeMemory';
import { mockViewport, WIDTH } from '../../kit/layout/matchMedia';
import { FileUploadError } from '../../../hooks/useFileUpload';
import type { InviteResponseDto } from '../../../api-client/types.gen';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../../utils/logger', () => ({
  logger: { error: vi.fn(), warn: vi.fn(), info: vi.fn(), debug: vi.fn(), log: vi.fn(), dev: vi.fn() },
}));
vi.mock('../../../shell/lounge/pieces/ShellDock', () => ({ ShellDockConnected: () => <div data-testid="dock" /> }));
vi.mock('../../../shell/lounge/pieces/call/ShellCall', () => ({ ShellCall: () => null }));
vi.mock('../../../shell/lounge/pieces/community/UserCard', () => ({ UserCardConnected: () => <p>your card</p> }));
vi.mock('../../../shell/lounge/pieces/AllCommunitiesSheet', () => ({ AllCommunitiesSheetConnected: () => null }));
vi.mock('../../../shell/lounge/pieces/signOutConfirm', () => ({
  SignOutConfirmHost: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));
vi.mock('../../../data/callSlot', () => ({ useCallSlotShown: () => false }));
vi.mock('../../../hooks/useAuthenticatedImage', () => ({
  useAuthenticatedImage: (id: string | null) => ({ blobUrl: id ? `blob:${id}` : null }),
}));

const mocks = vi.hoisted(() => ({ upload: vi.fn() }));
vi.mock('../../../hooks/useFileUpload', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  useFileUpload: () => ({ uploadFile: mocks.upload, isUploading: false, error: null, resetError: vi.fn() }),
}));

const API = 'http://localhost:3000/api';
const AT = '2026-01-01T00:00:00.000Z';

type Emoji = { id: string; communityId: string; name: string; fileId: string; createdBy: string | null; createdAt: string };
const emoji = (name: string, overrides: Partial<Emoji> = {}): Emoji => ({
  id: `e-${name}`,
  communityId: 'c-1',
  name,
  fileId: `f-${name}`,
  createdBy: 'u-me',
  createdAt: AT,
  ...overrides,
});

let requests: { method: string; path: string; body?: unknown }[];
let emojis: Emoji[];
let communityActions: string[];
let conflict: boolean;

const record = async (request: Request, path: string) => {
  const text = await request.text();
  requests.push({ method: request.method, path, body: text ? JSON.parse(text) : undefined });
};

beforeEach(() => {
  requests = [];
  emojis = [emoji('party'), emoji('thumbsup')];
  communityActions = ['MANAGE_EMOJIS'];
  conflict = false;
  mocks.upload.mockReset().mockResolvedValue({ id: 'f-new' });
  forgetRouteMemory();
  forgetSettingsReturn();
  mockViewport(WIDTH.wide);
  server.use(
    // Where the path falls back to when the section is not allowed.
    http.get(`${API}/invite`, () => HttpResponse.json<InviteResponseDto[]>([])),
    http.get(`${API}/users/profile`, () => HttpResponse.json({ id: 'u-me', username: 'alexk', role: 'USER' })),
    http.get(`${API}/roles/my/community/:id`, () =>
      HttpResponse.json({ userId: 'u-me', resourceId: 'c-1', resourceType: 'COMMUNITY', roles: [{ id: 'r-1', name: 'Role', actions: communityActions }] }),
    ),
    http.get(`${API}/roles/my/instance`, () => HttpResponse.json({ userId: 'u-me', resourceId: null, resourceType: 'INSTANCE', roles: [] })),
    http.get(`${API}/community/c-1`, () => HttpResponse.json({ id: 'c-1', name: 'Couch Co-op', description: null, avatar: null, banner: null, createdAt: AT })),
    http.get(`${API}/custom-emoji/community/c-1`, () => HttpResponse.json(emojis)),
    http.post(`${API}/custom-emoji/community/c-1`, async ({ request }) => {
      await record(request, 'custom-emoji');
      if (conflict) return HttpResponse.json({ statusCode: 409, message: 'An emoji named ":party:" already exists' }, { status: 409 });
      const body = requests[requests.length - 1].body as { name: string; fileId: string };
      const created = emoji(body.name, { fileId: body.fileId });
      emojis = [...emojis, created];
      return HttpResponse.json(created, { status: 201 });
    }),
    http.delete(`${API}/custom-emoji/community/c-1/:emojiId`, async ({ request, params }) => {
      await record(request, `custom-emoji/${String(params.emojiId)}`);
      emojis = emojis.filter((entry) => entry.id !== params.emojiId);
      return new HttpResponse(null, { status: 204 });
    }),
  );
});

function Where(): React.JSX.Element {
  const { pathname } = useLocation();
  return <p data-testid="where">{pathname}</p>;
}
function Settings({ section }: { section: boolean }): React.JSX.Element {
  const params = useParams();
  const { pathname } = useLocation();
  return <SettingsFrame screen={section ? communitySettingsSectionScreen : communitySettingsListScreen} params={params} resetKey={pathname} title={null} />;
}
function renderAt(path: string) {
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <Routes>
        <Route path="/community/:communityId/settings" element={<Settings section={false} />} />
        <Route path="/community/:communityId/settings/:section" element={<Settings section />} />
        <Route path="*" element={null} />
      </Routes>
      <Where />
      <ToastRegion />
    </KitProvider>,
    { routerProps: { initialEntries: [path] } },
  );
}

const fileInput = () => document.querySelector<HTMLInputElement>('input[type="file"]')!;

describe('Custom emoji', () => {
  it('lists the emoji as a table with their shortcode and when they were added', async () => {
    renderAt('/community/c-1/settings/custom-emoji');
    expect(await screen.findByRole('heading', { name: 'Custom emoji', level: 2 })).toBeInTheDocument();
    const table = await screen.findByRole('table', { name: 'Custom emoji' });
    const rows = within(table).getAllByRole('row').slice(1);
    expect(rows.map((row) => row.textContent)).toEqual([
      expect.stringContaining(':party:'),
      expect.stringContaining(':thumbsup:'),
    ]);
    expect(rows[0]).toHaveTextContent('Added Jan 1, 2026');
  });

  it('adds one: the image uploads first, then the shortcode is created and the form resets', async () => {
    const { user } = renderAt('/community/c-1/settings/custom-emoji');
    await screen.findByRole('button', { name: 'Add emoji' });
    const image = new File(['png'], 'party.png', { type: 'image/png' });
    await user.upload(fileInput(), image);
    await user.type(screen.getByRole('textbox', { name: 'Shortcode' }), 'Party_Ball');
    expect(screen.getByRole('textbox', { name: 'Shortcode' })).toHaveValue('party_ball');
    await user.click(screen.getByRole('button', { name: 'Add emoji' }));
    await waitFor(() =>
      expect(mocks.upload).toHaveBeenCalledWith(image, { resourceType: 'CUSTOM_EMOJI', resourceId: 'c-1' }),
    );
    await waitFor(() => expect(requests).toEqual([{ method: 'POST', path: 'custom-emoji', body: { name: 'party_ball', fileId: 'f-new' } }]));
    expect(await screen.findByRole('table', { name: 'Custom emoji' })).toHaveTextContent(':party_ball:');
    expect(screen.getByRole('textbox', { name: 'Shortcode' })).toHaveValue('');
  });

  it('checks the shortcode and the picked image before uploading anything', async () => {
    const { user } = renderAt('/community/c-1/settings/custom-emoji');
    await user.click(await screen.findByRole('button', { name: 'Add emoji' }));
    expect(screen.getByText(/Enter a shortcode for the emoji\./)).toBeInTheDocument();
    expect(screen.getByText(/Choose an image file/)).toBeInTheDocument();
    expect(mocks.upload).not.toHaveBeenCalled();

    await user.type(screen.getByRole('textbox', { name: 'Shortcode' }), '12');
    expect(screen.getByText(/include at least one letter/)).toBeInTheDocument();

    await user.clear(screen.getByRole('textbox', { name: 'Shortcode' }));
    await user.type(screen.getByRole('textbox', { name: 'Shortcode' }), 'big');
    await user.upload(fileInput(), new File([new Uint8Array(300 * 1024)], 'big.png', { type: 'image/png' }));
    await user.click(screen.getByRole('button', { name: 'Add emoji' }));
    expect(screen.getByText(/Choose an image file \(PNG, GIF, or WebP, max 256KB\)\./)).toBeInTheDocument();
    expect(mocks.upload).not.toHaveBeenCalled();
  });

  it("shows the server's reason when the upload is rejected", async () => {
    mocks.upload.mockRejectedValue(new FileUploadError(400, 'The image is 400KB; custom emoji may be 256KB at most.'));
    const { user } = renderAt('/community/c-1/settings/custom-emoji');
    await screen.findByRole('button', { name: 'Add emoji' });
    await user.upload(fileInput(), new File(['png'], 'party.png', { type: 'image/png' }));
    await user.type(screen.getByRole('textbox', { name: 'Shortcode' }), 'party');
    await user.click(screen.getByRole('button', { name: 'Add emoji' }));
    expect(
      await screen.findByText('The image is 400KB; custom emoji may be 256KB at most.'),
    ).toBeInTheDocument();
    expect(requests).toEqual([]);
  });

  it("says when the shortcode is taken", async () => {
    conflict = true;
    const { user } = renderAt('/community/c-1/settings/custom-emoji');
    await screen.findByRole('button', { name: 'Add emoji' });
    await user.upload(fileInput(), new File(['png'], 'party.png', { type: 'image/png' }));
    await user.type(screen.getByRole('textbox', { name: 'Shortcode' }), 'party');
    await user.click(screen.getByRole('button', { name: 'Add emoji' }));
    expect(await screen.findByText('That shortcode is already taken. Pick another one.')).toBeInTheDocument();
  });

  it('Delete asks first and removes the emoji', async () => {
    const { user } = renderAt('/community/c-1/settings/custom-emoji');
    await user.click(await screen.findByRole('button', { name: 'Delete :party:' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete :party:?' });
    expect(dialog).toHaveTextContent('Messages that use it fall back to the shortcode text.');
    await user.click(within(dialog).getByRole('button', { name: 'Delete emoji' }));
    await waitFor(() => expect(requests).toEqual([{ method: 'DELETE', path: 'custom-emoji/e-party', body: undefined }]));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Delete :party:' })).toBeNull());
  });

  it('without MANAGE_EMOJIS the section is not in the nav, and the path falls back to Invites', async () => {
    communityActions = ['CREATE_INVITE'];
    renderAt('/community/c-1/settings/custom-emoji');
    expect(await screen.findByRole('heading', { name: 'Invites', level: 2 })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Custom emoji/ })).toBeNull();
  });

  it('an empty list and a failing list each say so', async () => {
    emojis = [];
    const { unmount } = renderAt('/community/c-1/settings/custom-emoji');
    expect(await screen.findByText(/No custom emoji yet/)).toBeInTheDocument();
    unmount();

    server.use(http.get(`${API}/custom-emoji/community/c-1`, () => HttpResponse.json({ message: 'Server error' }, { status: 500 })));
    renderAt('/community/c-1/settings/custom-emoji');
    expect(await screen.findByText("Couldn't load the custom emoji.")).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });
});
