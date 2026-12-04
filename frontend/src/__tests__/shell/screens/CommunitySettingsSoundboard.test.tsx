/**
 * Community settings > Soundboard (#848 C4, M2), with the real SettingsFrame and MSW: the sound list with its preview,
 * Add sound (the name, optional emoji and clip checked before the upload), delete behind a confirm, what a manager who
 * may only add or only delete sees, and the empty and failing list.
 */
import React from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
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
vi.mock('../../../hooks/useAuthenticatedFile', () => ({
  useAuthenticatedFile: () => ({ blobUrl: null, isLoadingBlob: false, error: null }),
  useAuthenticatedImage: () => ({ blobUrl: null }),
}));

const mocks = vi.hoisted(() => ({ upload: vi.fn() }));
vi.mock('../../../hooks/useFileUpload', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  useFileUpload: () => ({ uploadFile: mocks.upload, isUploading: false, error: null, resetError: vi.fn() }),
}));

const API = 'http://localhost:3000/api';
const AT = '2026-01-01T00:00:00.000Z';

type Sound = { id: string; communityId: string; name: string; emoji: string | null; fileId: string; createdBy: string | null; createdAt: string };
const sound = (name: string, overrides: Partial<Sound> = {}): Sound => ({
  id: `s-${name}`,
  communityId: 'c-1',
  name,
  emoji: null,
  fileId: `f-${name}`,
  createdBy: 'u-me',
  createdAt: AT,
  ...overrides,
});

let requests: { method: string; path: string; body?: unknown }[];
let sounds: Sound[];
let communityActions: string[];
let conflict: boolean;

const record = async (request: Request, path: string) => {
  const text = await request.text();
  requests.push({ method: request.method, path, body: text ? JSON.parse(text) : undefined });
};

beforeEach(() => {
  requests = [];
  sounds = [sound('Air horn', { emoji: '📯' }), sound('Sad trombone')];
  communityActions = ['READ_SOUNDBOARD_SOUND', 'CREATE_SOUNDBOARD_SOUND', 'DELETE_SOUNDBOARD_SOUND'];
  conflict = false;
  mocks.upload.mockReset().mockResolvedValue({ id: 'f-new' });
  forgetRouteMemory();
  forgetSettingsReturn();
  mockViewport(WIDTH.wide);
  server.use(
    http.get(`${API}/users/profile`, () => HttpResponse.json({ id: 'u-me', username: 'alexk', role: 'USER' })),
    http.get(`${API}/roles/my/community/:id`, () =>
      HttpResponse.json({ userId: 'u-me', resourceId: 'c-1', resourceType: 'COMMUNITY', roles: [{ id: 'r-1', name: 'Role', actions: communityActions }] }),
    ),
    http.get(`${API}/roles/my/instance`, () => HttpResponse.json({ userId: 'u-me', resourceId: null, resourceType: 'INSTANCE', roles: [] })),
    http.get(`${API}/community/c-1`, () => HttpResponse.json({ id: 'c-1', name: 'Couch Co-op', description: null, avatar: null, banner: null, createdAt: AT })),
    http.get(`${API}/soundboard/community/c-1`, () => HttpResponse.json(sounds)),
    http.post(`${API}/soundboard/community/c-1`, async ({ request }) => {
      await record(request, 'soundboard');
      if (conflict) return HttpResponse.json({ statusCode: 409, message: 'A soundboard sound named "Air horn" already exists' }, { status: 409 });
      const body = requests[requests.length - 1].body as { name: string; emoji?: string; fileId: string };
      const created = sound(body.name, { emoji: body.emoji ?? null, fileId: body.fileId });
      sounds = [...sounds, created];
      return HttpResponse.json(created, { status: 201 });
    }),
    http.delete(`${API}/soundboard/community/c-1/:soundId`, async ({ request, params }) => {
      await record(request, `soundboard/${String(params.soundId)}`);
      sounds = sounds.filter((entry) => entry.id !== params.soundId);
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

describe('Soundboard', () => {
  it('lists the sounds with their emoji, preview and delete', async () => {
    renderAt('/community/c-1/settings/soundboard');
    expect(await screen.findByRole('heading', { name: 'Soundboard', level: 2 })).toBeInTheDocument();
    const table = await screen.findByRole('table', { name: 'Soundboard' });
    expect(table).toHaveTextContent('Air horn');
    expect(table).toHaveTextContent('📯');
    expect(table).toHaveTextContent('Sad trombone');
    expect(within(table).getByRole('button', { name: 'Play Air horn' })).toBeInTheDocument();
    expect(within(table).getByRole('button', { name: 'Delete Air horn' })).toBeInTheDocument();
  });

  it('Add sound uploads the clip first, then creates the sound with its name and emoji', async () => {
    const { user } = renderAt('/community/c-1/settings/soundboard');
    await user.click(await screen.findByRole('button', { name: 'Add sound' }));
    const dialog = await screen.findByRole('dialog', { name: 'Add sound' });
    const clip = new File(['mp3'], 'horn.mp3', { type: 'audio/mpeg' });
    await user.upload(fileInput(), clip);
    expect(within(dialog).getByRole('textbox', { name: 'Name' })).toHaveValue('horn');
    await user.clear(within(dialog).getByRole('textbox', { name: 'Name' }));
    await user.type(within(dialog).getByRole('textbox', { name: 'Name' }), 'Big horn');
    await user.type(within(dialog).getByRole('textbox', { name: 'Emoji (optional)' }), '📢');
    await user.click(within(dialog).getByRole('button', { name: 'Add sound' }));
    await waitFor(() => expect(mocks.upload).toHaveBeenCalledWith(clip, { resourceType: 'SOUNDBOARD_SOUND', resourceId: 'c-1' }));
    await waitFor(() =>
      expect(requests).toEqual([{ method: 'POST', path: 'soundboard', body: { name: 'Big horn', emoji: '📢', fileId: 'f-new' } }]),
    );
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Add sound' })).toBeNull());
    expect(screen.getByRole('table', { name: 'Soundboard' })).toHaveTextContent('Big horn');
  });

  it('checks the name, emoji and clip before uploading anything', async () => {
    const { user } = renderAt('/community/c-1/settings/soundboard');
    await user.click(await screen.findByRole('button', { name: 'Add sound' }));
    const dialog = await screen.findByRole('dialog', { name: 'Add sound' });
    await user.click(within(dialog).getByRole('button', { name: 'Add sound' }));
    expect(within(dialog).getByText(/Choose an audio file/)).toBeInTheDocument();

    await user.type(within(dialog).getByRole('textbox', { name: 'Name' }), 'bad!');
    expect(within(dialog).getByText('Use letters, numbers, spaces, underscores and hyphens only.')).toBeInTheDocument();
    await user.clear(within(dialog).getByRole('textbox', { name: 'Name' }));

    await user.upload(fileInput(), new File([new Uint8Array(2 * 1024 * 1024)], 'big.mp3', { type: 'audio/mpeg' }));
    await user.click(within(dialog).getByRole('button', { name: 'Add sound' }));
    expect(await within(dialog).findByText('Sound is too large. Maximum size is 1MB.')).toBeInTheDocument();
    expect(mocks.upload).not.toHaveBeenCalled();
  });

  it('checks a name emptied after the file filled it before uploading anything', async () => {
    const { user } = renderAt('/community/c-1/settings/soundboard');
    await user.click(await screen.findByRole('button', { name: 'Add sound' }));
    const dialog = await screen.findByRole('dialog', { name: 'Add sound' });
    await user.upload(fileInput(), new File(['mp3'], 'horn.mp3', { type: 'audio/mpeg' }));
    const name = within(dialog).getByRole('textbox', { name: 'Name' });
    expect(name).toHaveValue('horn');
    await user.clear(name);
    await user.click(within(dialog).getByRole('button', { name: 'Add sound' }));
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('Enter a name for the sound.');
    expect(mocks.upload).not.toHaveBeenCalled();
    expect(requests).toEqual([]);
  });

  it("shows the server's reason when the upload is rejected", async () => {
    mocks.upload.mockRejectedValue(new FileUploadError(400, 'The sound is 40 seconds long. Keep clips to 30 seconds or less.'));
    const { user } = renderAt('/community/c-1/settings/soundboard');
    await user.click(await screen.findByRole('button', { name: 'Add sound' }));
    const dialog = await screen.findByRole('dialog', { name: 'Add sound' });
    await user.upload(fileInput(), new File(['mp3'], 'horn.mp3', { type: 'audio/mpeg' }));
    await user.click(within(dialog).getByRole('button', { name: 'Add sound' }));
    expect(
      await within(dialog).findByText('The sound is 40 seconds long. Keep clips to 30 seconds or less.'),
    ).toBeInTheDocument();
    expect(requests).toEqual([]);
  });

  it('rejects MP4 but lets a clip with no reported type through to the server', async () => {
    const { user } = renderAt('/community/c-1/settings/soundboard');
    await user.click(await screen.findByRole('button', { name: 'Add sound' }));
    const dialog = await screen.findByRole('dialog', { name: 'Add sound' });
    // Past the input's accept list (which excludes MP4) to exercise the file check itself.
    Object.defineProperty(fileInput(), 'files', {
      value: [new File(['mp4'], 'clip.m4a', { type: 'audio/mp4' })],
      configurable: true,
    });
    fireEvent.change(fileInput());
    await user.click(within(dialog).getByRole('button', { name: 'Add sound' }));
    expect(await within(dialog).findByText('Choose an MP3, WAV, OGG, WebM, or AAC file.')).toBeInTheDocument();
    expect(mocks.upload).not.toHaveBeenCalled();

    Object.defineProperty(fileInput(), 'files', {
      value: [new File(['aac'], 'clip.m4a', { type: '' })],
      configurable: true,
    });
    fireEvent.change(fileInput());
    await user.click(within(dialog).getByRole('button', { name: 'Add sound' }));
    await waitFor(() =>
      expect(mocks.upload).toHaveBeenCalledWith(expect.any(File), { resourceType: 'SOUNDBOARD_SOUND', resourceId: 'c-1' }),
    );
    await waitFor(() =>
      expect(requests).toEqual([{ method: 'POST', path: 'soundboard', body: { name: 'clip', fileId: 'f-new' } }]),
    );
  });

  it("says when a sound's name is taken", async () => {
    conflict = true;
    const { user } = renderAt('/community/c-1/settings/soundboard');
    await user.click(await screen.findByRole('button', { name: 'Add sound' }));
    const dialog = await screen.findByRole('dialog', { name: 'Add sound' });
    await user.upload(fileInput(), new File(['mp3'], 'horn.mp3', { type: 'audio/mpeg' }));
    await user.click(within(dialog).getByRole('button', { name: 'Add sound' }));
    expect(await within(dialog).findByText(/already exists/)).toBeInTheDocument();
  });

  it('Delete asks first and removes the sound', async () => {
    const { user } = renderAt('/community/c-1/settings/soundboard');
    await user.click(await screen.findByRole('button', { name: 'Delete Air horn' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete Air horn?' });
    await user.click(within(dialog).getByRole('button', { name: 'Delete sound' }));
    await waitFor(() => expect(requests).toEqual([{ method: 'DELETE', path: 'soundboard/s-Air horn', body: undefined }]));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Delete Air horn' })).toBeNull());
  });

  it('a manager who may only add sees no Delete; one who may only delete sees no Add', async () => {
    communityActions = ['READ_SOUNDBOARD_SOUND', 'CREATE_SOUNDBOARD_SOUND'];
    const first = renderAt('/community/c-1/settings/soundboard');
    expect(await screen.findByRole('button', { name: 'Add sound' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Delete / })).toBeNull();
    first.unmount();

    communityActions = ['READ_SOUNDBOARD_SOUND', 'DELETE_SOUNDBOARD_SOUND'];
    renderAt('/community/c-1/settings/soundboard');
    expect(await screen.findByRole('table', { name: 'Soundboard' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add sound' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Delete Air horn' })).toBeInTheDocument();
  });

  it('cannot list the sounds without READ_SOUNDBOARD_SOUND, and an empty or failing list says so', async () => {
    communityActions = ['CREATE_SOUNDBOARD_SOUND'];
    const first = renderAt('/community/c-1/settings/soundboard');
    expect(await screen.findByText(/don't have permission to listen/)).toBeInTheDocument();
    first.unmount();

    communityActions = ['READ_SOUNDBOARD_SOUND', 'CREATE_SOUNDBOARD_SOUND'];
    sounds = [];
    const second = renderAt('/community/c-1/settings/soundboard');
    expect(await screen.findByText(/No sounds yet/)).toBeInTheDocument();
    second.unmount();

    server.use(http.get(`${API}/soundboard/community/c-1`, () => HttpResponse.json({ message: 'Server error' }, { status: 500 })));
    renderAt('/community/c-1/settings/soundboard');
    expect(await screen.findByText("Couldn't load the soundboard.")).toBeInTheDocument();
  });
});
