/**
 * Settings > Profile in the new shell (#848 C4, U2), in the real SettingsFrame: the preview, the draft with its
 * unsaved-changes footer, the picture pickers, and the save.
 */
import React from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { Route, Routes, useLocation, useParams } from 'react-router-dom';
import { server } from '../../msw/server';
import { renderWithProviders } from '../../test-utils';
import { KitProvider } from '../../../kit';
import { FileCacheProvider } from '../../../contexts/AvatarCacheContext';
import { ToastRegion } from '../../../kit/display/ToastRegion';
import { SettingsFrame } from '../../../shell/lounge/frame/SettingsFrame';
import { userSettingsListScreen, userSettingsSectionScreen } from '../../../shell/lounge/screens/UserSettingsScreen';
import { forgetSettingsReturn } from '../../../shell/lounge/screens/settings/sections';
import { forgetRouteMemory } from '../../../shell/routeMemory';
import { mockViewport, WIDTH } from '../../kit/layout/matchMedia';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../../utils/logger', () => ({
  logger: { error: vi.fn(), warn: vi.fn(), info: vi.fn(), debug: vi.fn(), log: vi.fn() },
}));
vi.mock('../../../shell/lounge/pieces/ShellDock', () => ({ ShellDockConnected: () => <div data-testid="dock" /> }));
vi.mock('../../../shell/lounge/pieces/call/ShellCall', () => ({ ShellCall: () => null }));
vi.mock('../../../shell/lounge/pieces/community/UserCard', () => ({ UserCardConnected: () => <p>your card</p> }));
vi.mock('../../../shell/lounge/pieces/AllCommunitiesSheet', () => ({ AllCommunitiesSheetConnected: () => null }));
vi.mock('../../../shell/lounge/pieces/signOutConfirm', () => ({
  SignOutConfirmHost: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));
vi.mock('../../../data/callSlot', () => ({ useCallSlotShown: () => false }));
// jsdom can't decode a picture: each pick is taken as a moving one, uploaded as picked (the crop has its own tests).
vi.mock('../../../kit/fields/openPicture', () => ({ openPicture: vi.fn(async (file: File) => file) }));
const uploads = vi.hoisted(() => [] as string[]);
vi.mock('../../../hooks/useFileUpload', () => ({
  useFileUpload: () => ({
    uploadFile: async (file: File, options: { resourceType: string }) => {
      uploads.push(`${options.resourceType} ${file.name}`);
      return { id: `file-${file.name}` };
    },
    isUploading: false,
    error: null,
    resetError: () => undefined,
  }),
}));

const API = 'http://localhost:3000/api';
let patches: Record<string, unknown>[];

beforeEach(() => {
  patches = [];
  uploads.length = 0;
  forgetRouteMemory();
  forgetSettingsReturn();
  mockViewport(WIDTH.wide);
  // The toast's motion check: the width fake answers widths only.
  const byWidth = window.matchMedia;
  window.matchMedia = (query: string) =>
    query.includes('prefers-reduced-motion')
      ? ({ matches: false, media: query, onchange: null, addEventListener: () => undefined, removeEventListener: () => undefined, addListener: () => undefined, removeListener: () => undefined, dispatchEvent: () => false } as MediaQueryList)
      : byWidth(query);
  let stored: Record<string, unknown> = {
    id: 'me-1',
    username: 'mira',
    displayName: 'Mira',
    avatarUrl: null,
    bannerUrl: null,
    bio: 'Plays bass.',
    status: null,
  };
  server.use(
    http.get(`${API}/users/profile`, () => HttpResponse.json(stored)),
    http.patch(`${API}/users/profile`, async ({ request }) => {
      const body = (await request.json()) as Record<string, unknown>;
      patches.push(body);
      stored = { ...stored, ...body };
      return HttpResponse.json(stored);
    }),
  );
  vi.spyOn(URL, 'createObjectURL').mockImplementation((file) => `blob:${(file as File).name}`);
  vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
});

function Where(): React.JSX.Element {
  return <p data-testid="where">{useLocation().pathname}</p>;
}

function Settings({ section }: { section: boolean }): React.JSX.Element {
  const params = useParams();
  const { pathname } = useLocation();
  return <SettingsFrame screen={section ? userSettingsSectionScreen : userSettingsListScreen} params={params} resetKey={pathname} title={null} />;
}

function renderAt(path: string) {
  return renderWithProviders(
    <FileCacheProvider>
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <Routes>
        <Route path="/settings" element={<Settings section={false} />} />
        <Route path="/settings/:section" element={<Settings section />} />
        <Route path="*" element={null} />
      </Routes>
      <Where />
      <ToastRegion />
    </KitProvider>
    </FileCacheProvider>,
    { routerProps: { initialEntries: [path] } },
  );
}

const preview = () => screen.getByRole('heading', { name: 'Preview' }).parentElement!;
const nav = () => screen.getByRole('navigation', { name: 'Settings sections' });

describe('User settings: Profile', () => {
  it('shows the saved profile in the fields and the preview, with no footer', async () => {
    renderAt('/settings/profile');
    expect(await screen.findByRole('textbox', { name: /Display name/ })).toHaveValue('Mira');
    expect(screen.getByRole('textbox', { name: /About me/ })).toHaveValue('Plays bass.');
    expect(within(preview()).getByRole('heading', { name: 'Mira' })).toBeInTheDocument();
    expect(within(preview()).getByText('@mira')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save changes' })).toBeNull();
    // No saved pictures: nothing to remove.
    expect(screen.queryByRole('button', { name: 'Remove avatar' })).toBeNull();
  });

  it('a change shows in the preview and the footer; Reset puts the saved profile back', async () => {
    const { user } = renderAt('/settings/profile');
    const name = await screen.findByRole('textbox', { name: /Display name/ });
    await user.clear(name);
    await user.type(name, 'Mira K');
    await user.type(screen.getByRole('textbox', { name: /Status/ }), 'On tour');
    expect(within(preview()).getByRole('heading', { name: 'Mira K' })).toBeInTheDocument();
    expect(within(preview()).getByText('On tour')).toBeInTheDocument();
    expect(screen.getByText('2 unsaved changes')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Reset' }));
    expect(name).toHaveValue('Mira');
    expect(screen.queryByRole('button', { name: 'Save changes' })).toBeNull();
  });

  it('saves only what changed, with a picked avatar uploaded first, and says so', async () => {
    const { user } = renderAt('/settings/profile');
    await screen.findByRole('textbox', { name: /Display name/ });
    fireEvent.change(screen.getByLabelText('Choose a new avatar'), { target: { files: [new File(['x'], 'me.png', { type: 'image/png' })] } });
    expect(await screen.findByRole('button', { name: 'Remove avatar' })).toBeInTheDocument();
    await user.type(screen.getByRole('textbox', { name: /About me/ }), ' And drums.');
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(patches).toEqual([{ bio: 'Plays bass. And drums.', avatar: 'file-me.png' }]));
    expect(uploads).toEqual(['USER_AVATAR me.png']);
    await waitFor(() => expect(document.querySelector('[data-kit-toast-region]')).toHaveTextContent('Profile saved'));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Save changes' })).toBeNull());
  });

  it('refuses a picture it cannot use, and says why', async () => {
    renderAt('/settings/profile');
    await screen.findByRole('textbox', { name: /Display name/ });
    fireEvent.change(screen.getByLabelText('Choose a new banner'), { target: { files: [new File(['x'], 'b.bmp', { type: 'image/bmp' })] } });
    expect(await screen.findByText('Pick a JPEG, PNG, GIF or WebP image.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save changes' })).toBeNull();
  });

  it('an empty display name is not saved and is marked', async () => {
    const { user } = renderAt('/settings/profile');
    await user.clear(await screen.findByRole('textbox', { name: /Display name/ }));
    // The preview falls back to the username meanwhile.
    expect(within(preview()).getByRole('heading', { name: 'mira' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    expect(await screen.findByText('Enter a display name.')).toBeInTheDocument();
    expect(screen.getByText('Fix the fields marked above.')).toBeInTheDocument();
    expect(patches).toEqual([]);
  });

  it('leaving with unsaved changes stays and flags the footer', async () => {
    const { user } = renderAt('/settings/profile');
    await user.type(await screen.findByRole('textbox', { name: /Status/ }), 'Away');
    await user.click(within(nav()).getByRole('button', { name: /^Sessions/ }));
    expect(screen.getByTestId('where')).toHaveTextContent('/settings/profile');
    expect(await screen.findByText('Careful — you have unsaved changes')).toBeInTheDocument();
  });
});
