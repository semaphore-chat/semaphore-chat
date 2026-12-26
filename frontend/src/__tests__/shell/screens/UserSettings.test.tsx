/**
 * The shell's user settings (#848 C4, U1a): the sections on the `settings` template, on the data hooks the old
 * page shares, with the real SettingsFrame (its shell pieces are stand-ins, as in TemplateFrames.test).
 */
import React from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { delay, http, HttpResponse } from 'msw';
import { Route, Routes, useLocation, useParams } from 'react-router-dom';
import { nearestAccent } from '@semaphore-chat/shared';
import { server } from '../../msw/server';
import { namedThemes } from '@semaphore-chat/shared';
import { createAppearanceSettings, renderWithProviders } from '../../test-utils';
import { KitProvider } from '../../../kit';
import { FileCacheProvider } from '../../../contexts/AvatarCacheContext';
import { ToastRegion } from '../../../kit/display/ToastRegion';
import { SettingsFrame } from '../../../shell/lounge/frame/SettingsFrame';
import { userSettingsListScreen, userSettingsSectionScreen } from '../../../shell/lounge/screens/UserSettingsScreen';
import { _resetInstallPromptForTests } from '../../../utils/installPrompt';
import { forgetSettingsReturn } from '../../../shell/lounge/screens/settings/sections';
import { forgetRouteMemory, notePathname } from '../../../shell/routeMemory';
import { ThemeProvider, useTheme } from '../../../contexts/ThemeContext';
import { useThemeSync } from '../../../hooks/useThemeSync';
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
vi.mock('../../../shell/lounge/pieces/call/ShellCall', () => ({ ShellCall: () => <button type="button">Deafen</button> }));
vi.mock('../../../shell/lounge/pieces/community/UserCard', () => ({ UserCardConnected: () => <p>your card</p> }));
vi.mock('../../../shell/lounge/pieces/AllCommunitiesSheet', () => ({ AllCommunitiesSheetConnected: () => null }));
vi.mock('../../../shell/lounge/pieces/signOutConfirm', () => ({
  SignOutConfirmHost: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));
vi.mock('../../../data/callSlot', () => ({ useCallSlotShown: () => false }));
// The voice section is its own test (VoiceVideoSection.test): here it only has to be the section the row opens.
vi.mock('../../../shell/lounge/screens/settings/VoiceVideoSection', () => ({
  VoiceVideoSection: () => <h2>Voice &amp; video</h2>,
}));
const permission = vi.hoisted(() => ({ isEnabled: true, isDenied: false, isSupported: true }));
vi.mock('../../../hooks/useNotificationPermission', () => ({
  useNotificationPermission: () => ({ ...permission, isRequesting: false, requestPermission: vi.fn(async () => 'granted') }),
}));
vi.mock('../../../hooks/usePushNotifications', () => ({
  usePushNotifications: () => ({
    isSupported: false,
    isServerEnabled: false,
    isSubscribed: false,
    hasPermission: true,
    isLoading: false,
    error: null,
    subscribe: vi.fn(),
    unsubscribe: vi.fn(),
    toggle: vi.fn(),
  }),
}));
vi.mock('../../../utils/pushSubscription', () => ({
  isPushSupported: () => false,
  hasNotificationPermission: () => false,
  getCurrentPushSubscription: vi.fn(),
  extractSubscriptionData: vi.fn(),
}));

const API = 'http://localhost:3000/api';

const notificationRow = {
  id: 'n-1',
  userId: 'u-1',
  desktopEnabled: true,
  playSound: true,
  soundType: 'default',
  doNotDisturb: false,
  dndStartTime: '22:00',
  dndEndTime: '08:00',
  defaultChannelLevel: 'mentions',
  dmNotifications: true,
  createdAt: '2026-01-01T00:00:00.000Z',
  updatedAt: '2026-01-01T00:00:00.000Z',
};

const session = (id: string, isCurrent: boolean) => ({
  id,
  deviceName: id === 'this' ? 'Firefox on Linux' : `Chrome on ${id}`,
  ipAddress: null,
  lastUsedAt: new Date().toISOString(),
  createdAt: '2026-01-01T00:00:00.000Z',
  isCurrent,
});

let requests: { method: string; path: string; body?: unknown }[];
let appearance: ReturnType<typeof createAppearanceSettings> | Record<string, unknown>;
let failNotificationSave: boolean;
const last = () => requests[requests.length - 1];

beforeEach(() => {
  requests = [];
  appearance = createAppearanceSettings({ loadRemoteContent: true });
  failNotificationSave = false;
  permission.isEnabled = true;
  permission.isDenied = false;
  vi.restoreAllMocks();
  _resetInstallPromptForTests();
  forgetRouteMemory();
  forgetSettingsReturn();
  mockViewport(WIDTH.wide);
  let sessions = [session('this', true), session('Windows', false), session('Android', false)];
  const record = async (request: Request, path: string) => {
    const text = request.method === 'GET' || request.method === 'DELETE' ? '' : await request.text();
    requests.push({ method: request.method, path, body: text ? JSON.parse(text) : undefined });
  };
  server.use(
    http.get(`${API}/notifications/settings`, () => HttpResponse.json(notificationRow)),
    http.put(`${API}/notifications/settings`, async ({ request }) => {
      await record(request, 'notifications');
      if (failNotificationSave) return HttpResponse.json({ message: 'nope' }, { status: 500 });
      return HttpResponse.json(notificationRow);
    }),
    http.get(`${API}/appearance-settings`, () => HttpResponse.json(appearance)),
    http.patch(`${API}/appearance-settings`, async ({ request }) => {
      await record(request, 'appearance');
      appearance = { ...appearance, ...(last()?.body as object) };
      return HttpResponse.json(appearance);
    }),
    http.get(`${API}/auth/sessions`, () => HttpResponse.json(sessions)),
    http.delete(`${API}/auth/sessions/:id`, async ({ request, params }) => {
      await record(request, `sessions/${String(params.id)}`);
      sessions = sessions.filter((entry) => entry.id !== params.id);
      return HttpResponse.json({ message: 'Session revoked' });
    }),
    http.delete(`${API}/auth/sessions`, async ({ request }) => {
      await record(request, 'sessions');
      sessions = sessions.filter((entry) => entry.isCurrent);
      return HttpResponse.json({ message: 'Signed out of 2 sessions', revokedCount: 2 });
    }),
  );
});

function Where(): React.JSX.Element {
  return <p data-testid="where">{useLocation().pathname}</p>;
}

function Settings({ section }: { section: boolean }): React.JSX.Element {
  const params = useParams();
  const { pathname } = useLocation();
  return (
    <SettingsFrame
      screen={section ? userSettingsSectionScreen : userSettingsListScreen}
      params={params}
      resetKey={pathname}
      title={null}
    />
  );
}

/** What the app theme shows for the same account: its named accent (it renders the nearest one). */
function ClassicProbe(): React.JSX.Element {
  useThemeSync();
  const { settings, matchSystem } = useTheme();
  return (
    <>
      <p data-testid="classic">{`${settings.accentColor} ${settings.baseColor} ${matchSystem ? 'system' : settings.mode}`}</p>
    </>
  );
}

function renderAt(path: string) {
  return renderWithProviders(
    <ThemeProvider>
      <FileCacheProvider>
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <Routes>
          <Route path="/settings" element={<Settings section={false} />} />
          <Route path="/settings/:section" element={<Settings section />} />
          <Route path="*" element={null} />
        </Routes>
        <Where />
        <ClassicProbe />
        <ToastRegion />
      </KitProvider>
    </FileCacheProvider>
    </ThemeProvider>,
    { routerProps: { initialEntries: [path] } },
  );
}

const nav = () => screen.getByRole('navigation', { name: 'Settings sections' });
const toast = () => document.querySelector<HTMLElement>('[data-kit-toast-region]');

describe('User settings: the nav', () => {
  it('lists Profile first, then the old page’s sections, Back first; the list path shows Profile at wide', async () => {
    renderAt('/settings');
    await screen.findByRole('textbox', { name: /Display name/ });
    const rows = within(nav()).getAllByRole('button').map((row) => row.textContent);
    expect(rows[0]).toContain('Back');
    expect(rows.slice(1)).toEqual(['Profile', 'Clips', 'Notifications', 'Voice & video', 'Appearance', 'Privacy', 'Sessions']);
    expect(within(nav()).getByRole('button', { name: /^Profile/ })).toHaveAttribute('aria-current');
  });

  it('adds "Get the app" where there is a native app, with the download in a new tab', async () => {
    const agent = vi
      .spyOn(navigator, 'userAgent', 'get')
      .mockReturnValue('Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/140.0.0.0');
    const open = vi.spyOn(window, 'open').mockReturnValue(null);
    const { user } = renderAt('/settings/app');
    expect(await screen.findByRole('heading', { name: 'Get the desktop app' })).toBeInTheDocument();
    expect(within(nav()).getByRole('button', { name: /^Get the app/ })).toHaveAttribute('aria-current');
    await user.click(screen.getByRole('button', { name: 'Download' }));
    expect(open).toHaveBeenCalledWith(
      'https://github.com/semaphore-chat/semaphore-chat/releases/latest/download/Semaphore-Chat-Windows.exe',
      '_blank',
      'noopener,noreferrer',
    );
    agent.mockRestore();
    open.mockRestore();
  });

  const REDUCED_ANDROID = 'Mozilla/5.0 (Linux; Android 10; K) Chrome/140.0.0.0 Mobile Safari/537.36';
  const MAC = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Chrome/140.0.0.0';
  const offerInstall = () => {
    const prompt = vi.fn(async () => undefined);
    const event = Object.assign(new Event('beforeinstallprompt', { cancelable: true }), {
      prompt,
      userChoice: Promise.resolve({ outcome: 'accepted', platform: 'web' }),
    });
    act(() => void window.dispatchEvent(event));
    return prompt;
  };

  it('keeps "Install the web app" beside the Android app', async () => {
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(REDUCED_ANDROID);
    vi.spyOn(navigator, 'platform', 'get').mockReturnValue('Linux armv81');
    const { user } = renderAt('/settings/app');
    const prompt = offerInstall();
    expect(await screen.findByRole('heading', { name: 'Get the Android app' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Install the web app' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Install' }));
    expect(prompt).toHaveBeenCalledTimes(1);
  });

  it('lists "Get the app" where only the web app can be installed', async () => {
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(MAC);
    renderAt('/settings/app');
    offerInstall();
    expect(await screen.findByRole('heading', { name: 'Install the web app' })).toBeInTheDocument();
    expect(within(nav()).getByRole('button', { name: /^Get the app/ })).toHaveAttribute('aria-current');
    expect(screen.queryByRole('button', { name: 'Download' })).toBeNull();
  });

  it('a row opens its section, Voice & video included', async () => {
    const { user } = renderAt('/settings/notifications');
    await user.click(await within(nav()).findByRole('button', { name: /^Sessions/ }));
    await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent('/settings/sessions'));
    expect(await screen.findByRole('heading', { name: 'Sessions' })).toBeInTheDocument();
    await user.click(within(nav()).getByRole('button', { name: /Voice & video/ }));
    await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent('/settings/voice'));
    expect(await screen.findByRole('heading', { name: 'Voice & video' })).toBeInTheDocument();
  });

  it('Back leaves settings to where they were opened from', async () => {
    notePathname('/community/c-1/channel/ch-1');
    notePathname('/settings/appearance');
    const { user } = renderAt('/settings/appearance');
    await user.click(await within(nav()).findByRole('button', { name: /^Back/ }));
    await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent('/community/c-1/channel/ch-1'));
  });

  it('entering from the old shell after an earlier visit goes Back home, not to the earlier path', async () => {
    notePathname('/community/c-1/channel/ch-1');
    notePathname('/settings/appearance');
    const first = renderAt('/settings/appearance');
    await screen.findByRole('heading', { name: 'Appearance' });
    first.unmount();
    // A page without the shell is not noted by the route memory: nothing came before this settings path.
    forgetRouteMemory();
    notePathname('/settings/appearance');
    const { user } = renderAt('/settings/appearance');
    await user.click(await within(nav()).findByRole('button', { name: /^Back/ }));
    await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent(/^\/$/));
  });

  it('Back with nowhere to return to goes home; Escape at wide does the same', async () => {
    const { user } = renderAt('/settings/appearance');
    await screen.findByRole('heading', { name: 'Appearance' });
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent(/^\/$/));
  });

  it('on a phone the list path shows only the list, with nothing chosen', async () => {
    mockViewport(WIDTH.phone);
    renderAt('/settings');
    const row = await within(nav()).findByRole('button', { name: /^Notifications/ });
    expect(row).not.toHaveAttribute('aria-current');
    expect(screen.queryByRole('heading', { name: 'Notifications' })).toBeNull();
  });
});

describe('User settings: Notifications', () => {
  it('a change pins the unsaved bar; Reset takes it away', async () => {
    const { user } = renderAt('/settings/notifications');
    await user.click(await screen.findByRole('switch', { name: /Direct messages/ }));
    expect(await screen.findByText('1 unsaved change')).toBeInTheDocument();
    await user.click(screen.getByRole('radio', { name: /All messages/ }));
    expect(screen.getByText('2 unsaved changes')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Reset' }));
    expect(screen.queryByText(/unsaved/)).toBeNull();
    expect(screen.getByRole('switch', { name: /Direct messages/ })).toHaveAttribute('aria-checked', 'true');
  });

  it('Save sends the draft and takes the bar away, with a toast', async () => {
    const { user } = renderAt('/settings/notifications');
    await user.click(await screen.findByRole('switch', { name: /Do Not Disturb/ }));
    expect(screen.getByLabelText('From')).toHaveValue('22:00');
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(screen.queryByText(/unsaved/)).toBeNull());
    expect(requests).toEqual([expect.objectContaining({ method: 'PUT', body: expect.objectContaining({ doNotDisturb: true }) })]);
    await waitFor(() => expect(toast()).toHaveTextContent('Notification settings saved'));
  });

  it('a failed save keeps the bar and says so', async () => {
    failNotificationSave = true;
    const { user } = renderAt('/settings/notifications');
    await user.click(await screen.findByRole('switch', { name: /Notification sounds/ }));
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    expect(await screen.findByText("Couldn't save. Try again.")).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeInTheDocument();
  });

  it('blocked notifications say so and turn the desktop switch off', async () => {
    permission.isEnabled = false;
    permission.isDenied = true;
    renderAt('/settings/notifications');
    expect(await screen.findByText(/blocked in this browser/)).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: /Desktop notifications/ })).toBeDisabled();
  });

  it('in Safari on an iPhone the switch reads off: nothing can notify there', async () => {
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X)');
    renderAt('/settings/notifications');
    const toggle = await screen.findByRole('switch', { name: /^Notifications/ });
    expect(toggle).toBeDisabled();
    expect(toggle).not.toBeChecked();
  });

  it('the bar goes with the section: leaving it is only possible after Reset or Save', async () => {
    const { user } = renderAt('/settings/notifications');
    await user.click(await screen.findByRole('switch', { name: /Direct messages/ }));
    await screen.findByText('1 unsaved change');
    await user.click(screen.getByRole('button', { name: 'Reset' }));
    await user.click(within(nav()).getByRole('button', { name: /^Appearance/ }));
    await screen.findByRole('heading', { name: 'Appearance' });
    expect(screen.queryByText(/unsaved/)).toBeNull();
  });

  describe('unsaved changes block leaving', () => {
    const careful = 'Careful — you have unsaved changes';
    const dirty = async (path = '/settings/notifications') => {
      notePathname('/community/c-1/channel/ch-1');
      notePathname(path);
      const view = renderAt(path);
      await view.user.click(await screen.findByRole('switch', { name: /Direct messages/ }));
      await screen.findByText('1 unsaved change');
      return view;
    };

    it('Escape stays, says so and focuses Save', async () => {
      const { user } = await dirty();
      await user.keyboard('{Escape}');
      expect(await screen.findByText(careful)).toBeInTheDocument();
      expect(screen.getByTestId('where')).toHaveTextContent('/settings/notifications');
      expect(screen.getByRole('button', { name: 'Save changes' })).toHaveFocus();
    });

    it('Back, a section row and Voice & video stay and say so', async () => {
      const { user } = await dirty();
      await user.click(within(nav()).getByRole('button', { name: /^Back/ }));
      expect(await screen.findByText(careful)).toBeInTheDocument();
      await user.click(within(nav()).getByRole('button', { name: /^Sessions/ }));
      await user.click(within(nav()).getByRole('button', { name: /Voice & video/ }));
      expect(screen.getByTestId('where')).toHaveTextContent('/settings/notifications');
      expect(screen.getByText(careful)).toBeInTheDocument();
      expect(screen.getByRole('button', { name: 'Save changes' })).toHaveFocus();
    });

    it('after Reset, leaving works', async () => {
      const { user } = await dirty();
      await user.keyboard('{Escape}');
      await screen.findByText(careful);
      await user.click(screen.getByRole('button', { name: 'Reset' }));
      await user.keyboard('{Escape}');
      await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent('/community/c-1/channel/ch-1'));
    });

    it('after Save, a section row works', async () => {
      const { user } = await dirty();
      await user.click(within(nav()).getByRole('button', { name: /^Sessions/ }));
      await screen.findByText(careful);
      await user.click(screen.getByRole('button', { name: 'Save changes' }));
      await waitFor(() => expect(screen.queryByText(/unsaved/)).toBeNull());
      await user.click(within(nav()).getByRole('button', { name: /^Sessions/ }));
      await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent('/settings/sessions'));
    });

    it('a new edit after a flag starts over with the count', async () => {
      const { user } = await dirty();
      await user.keyboard('{Escape}');
      await screen.findByText(careful);
      await user.click(screen.getByRole('radio', { name: /All messages/ }));
      expect(screen.getByText(careful)).toBeInTheDocument();
    });
  });

  it('a "Couldn\'t save" goes when the draft is reset, and on the next edit', async () => {
    failNotificationSave = true;
    const { user } = renderAt('/settings/notifications');
    await user.click(await screen.findByRole('switch', { name: /Notification sounds/ }));
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    await screen.findByText("Couldn't save. Try again.");
    await user.click(screen.getByRole('switch', { name: /Direct messages/ }));
    expect(screen.queryByText("Couldn't save. Try again.")).toBeNull();
    expect(screen.getByText('2 unsaved changes')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    await screen.findByText("Couldn't save. Try again.");
    await user.click(screen.getByRole('button', { name: 'Reset' }));
    await user.click(screen.getByRole('switch', { name: /Direct messages/ }));
    expect(screen.queryByText("Couldn't save. Try again.")).toBeNull();
    expect(screen.getByText('1 unsaved change')).toBeInTheDocument();
  });

  it('a retry after a load error shows the loading state, not the error', async () => {
    server.use(http.get(`${API}/notifications/settings`, () => HttpResponse.json({ message: 'no' }, { status: 500 })));
    const { user } = renderAt('/settings/notifications');
    await user.click(await screen.findByRole('button', { name: 'Try again' }));
    // Still failing: the error comes back; meanwhile the section was loading.
    server.use(
      http.get(`${API}/notifications/settings`, async () => {
        await delay(150);
        return HttpResponse.json(notificationRow);
      }),
    );
    await user.click(await screen.findByRole('button', { name: 'Try again' }));
    expect(await screen.findByLabelText('Loading notification settings')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Try again' })).toBeNull();
    expect(await screen.findByRole('switch', { name: /Desktop notifications/ })).toBeInTheDocument();
  });
});

describe('User settings: Notifications in Safari on an iPhone', () => {
  it('says to add the app to the Home Screen first', async () => {
    const userAgent = vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X)');
    renderAt('/settings/notifications');
    expect(await screen.findByText('Add to your Home Screen first')).toBeInTheDocument();
    expect(screen.getByText(/iPhone notifications work only in the installed app/)).toBeInTheDocument();
    userAgent.mockRestore();
  });
});

describe('User settings: Appearance on a server without themes', () => {
  beforeEach(() => {
    const { customBaseColor: _color, customIntensity: _intensity, ...old } = createAppearanceSettings();
    appearance = old;
  });

  it('a ready-made colour saves as its primary; the old shell shows that accent', async () => {
    const { user } = renderAt('/settings/appearance');
    await waitFor(() => expect(screen.getByTestId('classic')).toHaveTextContent('purple'));
    await user.click(await screen.findByRole('radio', { name: 'Rose' }));
    await waitFor(() => expect(last()).toEqual({ method: 'PATCH', path: 'appearance', body: { baseColor: '#f43f5e' } }));
    expect(screen.getByTestId('classic')).toHaveTextContent('rose #f43f5e');
    expect(screen.queryByText(/unsaved/)).toBeNull();
  });

  it('any other colour saves as the base colour; the old shell shows its nearest accent', async () => {
    const { user } = renderAt('/settings/appearance');
    await waitFor(() => expect(screen.getByTestId('classic')).toHaveTextContent('purple'));
    const hex = await screen.findByRole('textbox', { name: /Color \(hex\)/ });
    await user.clear(hex);
    await user.type(hex, '#12345');
    expect(screen.getByText('Enter a color like #8e75ff.')).toBeInTheDocument();
    await user.type(hex, '6');
    await waitFor(() => expect(last()).toEqual({ method: 'PATCH', path: 'appearance', body: { baseColor: '#123456' } }));
    expect(screen.getByTestId('classic')).toHaveTextContent(`${nearestAccent('#123456')} #123456`);
  });

  it('the color picker saves the color it rests on, once', async () => {
    renderAt('/settings/appearance');
    const picker = await screen.findByLabelText('Color picker');
    fireEvent.input(picker, { target: { value: '#102030' } });
    fireEvent.input(picker, { target: { value: '#123456' } });
    expect(screen.getByRole('textbox', { name: /Color \(hex\)/ })).toHaveValue('#123456');
    expect(requests).toEqual([]);
    fireEvent.blur(picker);
    await waitFor(() => expect(requests.map((r) => r.body)).toEqual([{ baseColor: '#123456' }]));
  });

  it('Match system turns the mode choice off; picking a mode turns it back on', async () => {
    const { user } = renderAt('/settings/appearance');
    await waitFor(() => expect(screen.getByTestId('classic')).toHaveTextContent('dark'));
    await user.click(await screen.findByRole('switch', { name: /Match system/ }));
    await waitFor(() => expect(last()?.body).toEqual({ matchSystem: true }));
    expect(screen.getByRole('radio', { name: 'Light' })).toBeDisabled();
    await user.click(screen.getByRole('switch', { name: /Match system/ }));
    await user.click(screen.getByRole('radio', { name: 'Light' }));
    await waitFor(() => expect(screen.getByTestId('classic')).toHaveTextContent('light'));
  });

  it('with Match system on, the disabled mode radio shows the mode in effect (the device prefers dark)', async () => {
    const { user } = renderAt('/settings/appearance');
    await user.click(await screen.findByRole('radio', { name: 'Light' }));
    await waitFor(() => expect(screen.getByRole('radio', { name: 'Light' })).toBeChecked());
    await user.click(screen.getByRole('switch', { name: /Match system/ }));
    await waitFor(() => expect(screen.getByRole('radio', { name: 'Dark' })).toBeChecked());
    expect(screen.getByRole('radio', { name: 'Light' })).not.toBeChecked();
  });

  it('intensity keeps the app’s words', async () => {
    const { user } = renderAt('/settings/appearance');
    await user.click(await screen.findByRole('radio', { name: /Vibrant/ }));
    await waitFor(() => expect(last()?.body).toEqual({ intensity: 'vibrant' }));
  });
});

describe('User settings: themes', () => {
  const open = () => renderAt('/settings/appearance');
  const grid = (mode: 'Dark' | 'Light') => screen.findByRole('radiogroup', { name: `${mode} themes` });
  const order = () => screen.getAllByRole('radiogroup', { name: / themes$/ }).map((g) => g.getAttribute('aria-label'));

  it('shows both grids, the mode in use first, and no grid on a server without them', async () => {
    const view = open();
    expect(within(await grid('Dark')).getByRole('radio', { name: 'Custom' })).toBeChecked();
    expect(order()).toEqual(['Dark themes', 'Light themes']);
    const light = within(await grid('Light'));
    expect(light.queryByRole('radio', { checked: true })).toBeNull();
    expect(within(await grid('Dark')).getAllByRole('radio')).toHaveLength(19);
    expect(light.getAllByRole('radio')).toHaveLength(16);
    view.unmount();
    const { customBaseColor: _color, ...old } = createAppearanceSettings();
    appearance = old;
    open();
    expect(await screen.findByRole('textbox', { name: /Color \(hex\)/ })).toBeInTheDocument();
    expect(screen.queryByRole('radiogroup', { name: / themes$/ })).toBeNull();
  });

  it('a tile reads its name, line and high contrast', async () => {
    open();
    expect(within(await grid('Dark')).getByRole('radio', { name: 'Chalkboard' })).toHaveAccessibleDescription(
      /outlines\. High contrast\.$/,
    );
  });

  it('picking a tile of the other mode switches the mode and keeps the grids where they are', async () => {
    const { user } = open();
    await user.click(within(await grid('Light')).getByRole('radio', { name: 'Lemonade' }));
    await waitFor(() => expect(last()?.body).toEqual({ themeMode: 'light', lightTheme: 'lemonade' }));
    expect(order()).toEqual(['Dark themes', 'Light themes']);
    expect(within(await grid('Dark')).queryByRole('radio', { checked: true })).toBeNull();
    // The mode buttons move the chosen mode's grid to the top.
    await user.click(screen.getByRole('radio', { name: 'Dark' }));
    await user.click(screen.getByRole('radio', { name: 'Light' }));
    expect(order()).toEqual(['Light themes', 'Dark themes']);
  });

  it('arrow keys move through a grid and pick', async () => {
    const { user } = open();
    within(await grid('Dark')).getByRole('radio', { name: 'Custom' }).focus();
    await user.keyboard('{ArrowRight}');
    await waitFor(() => expect(last()?.body).toEqual({ darkTheme: 'midnight' }));
    expect(within(await grid('Dark')).getByRole('radio', { name: 'Midnight' })).toBeChecked();
  });

  it('with Match system on both grids show a pick, captioned', async () => {
    appearance = createAppearanceSettings({ matchSystem: true, darkTheme: 'ember', lightTheme: 'peach' });
    open();
    expect(within(await grid('Dark')).getByRole('radio', { name: 'Ember' })).toBeChecked();
    expect(within(await grid('Light')).getByRole('radio', { name: 'Peach' })).toBeChecked();
    expect(screen.getByText('Used when your device is dark.')).toBeInTheDocument();
    expect(screen.getByText('Used when your device is light.')).toBeInTheDocument();
  });

  it('Start from this theme copies its colors into Custom, with no moved-accent line; Reset clears it', async () => {
    appearance = createAppearanceSettings({ themeMode: 'light', lightTheme: 'peach' });
    const { user } = open();
    await user.click(await screen.findByRole('button', { name: 'Start from this theme' }));
    const peach = namedThemes.find((t) => t.id === 'peach')!;
    await waitFor(() =>
      expect(last()?.body).toEqual({
        lightTheme: null,
        customLight: { base: peach.base, accent: peach.accent, tint: peach.tint, shade: peach.shade },
      }),
    );
    expect(within(await grid('Light')).getByRole('radio', { name: 'Custom' })).toBeChecked();
    expect(screen.queryByText(/so it stands out/)).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Reset' }));
    await waitFor(() => expect(last()?.body).toEqual({ lightTheme: null, customLight: null }));
  });

  it('says what a copy leaves out', async () => {
    appearance = createAppearanceSettings({ darkTheme: 'arcade' });
    open();
    expect(await screen.findByText('Your copy comes without the colored frame.')).toBeInTheDocument();
  });

  it('says when the chosen accent was made lighter', async () => {
    const { user } = open();
    const accent = await screen.findByRole('textbox', { name: /Accent \(hex\)/ });
    await user.clear(accent);
    await user.type(accent, '#050505');
    expect(await screen.findByText('Made lighter so it stands out.')).toBeInTheDocument();
    await waitFor(() =>
      expect(last()?.body).toEqual({
        darkTheme: null,
        customDark: { base: '#8e75ff', accent: '#050505', tint: 1, shade: 'normal' },
      }),
    );
  });

  it('a save that failed says so, and Try again sends it', async () => {
    server.use(
      http.patch(`${API}/appearance-settings`, () => new HttpResponse(null, { status: 500 }), { once: true }),
    );
    const { user } = open();
    await user.click(within(await grid('Dark')).getByRole('radio', { name: 'Ember' }));
    expect(await screen.findByText("Your change wasn't saved.")).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(last()?.body).toEqual({ darkTheme: 'ember' }));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Try again' })).toBeNull());
  });

  it('the "not saved" line goes when the person goes back to what is saved', async () => {
    server.use(
      http.patch(`${API}/appearance-settings`, () => new HttpResponse(null, { status: 500 }), { once: true }),
    );
    const { user } = open();
    await user.click(within(await grid('Dark')).getByRole('radio', { name: 'Ember' }));
    expect(await screen.findByText("Your change wasn't saved.")).toBeInTheDocument();
    await user.click(within(await grid('Dark')).getByRole('radio', { name: 'Custom' }));
    await waitFor(() => expect(screen.queryByText("Your change wasn't saved.")).toBeNull());
    expect(requests).toEqual([]);
  });

  it('says nothing about an accent the person has not changed', async () => {
    appearance = createAppearanceSettings({ customBaseColor: '#1e3a5f' });
    const { user } = open();
    const background = await screen.findByRole('textbox', { name: /Background \(hex\)/ });
    await user.clear(background);
    await user.type(background, '#14b8a6');
    await waitFor(() => expect(last()?.body).toMatchObject({ customDark: { base: '#14b8a6', accent: '#1e3a5f' } }));
    expect(screen.queryByText(/so it stands out/)).toBeNull();
  });

  it('dragging the accent picker draws each color and saves once', async () => {
    const { user } = open();
    const picker = await screen.findByLabelText('Accent picker');
    for (const hex of ['#201000', '#402000', '#050505']) fireEvent.input(picker, { target: { value: hex } });
    expect(screen.getByRole('textbox', { name: /Accent \(hex\)/ })).toHaveValue('#050505');
    expect(screen.getByText('Made lighter so it stands out.')).toBeInTheDocument();
    expect(requests).toEqual([]);
    await waitFor(() => expect(requests).toHaveLength(1), { timeout: 3000 });
    expect(last()?.body).toEqual({
      darkTheme: null,
      customDark: { base: '#8e75ff', accent: '#050505', tint: 1, shade: 'normal' },
    });
    // Typing still works beside it.
    const accent = screen.getByRole('textbox', { name: /Accent \(hex\)/ });
    await user.clear(accent);
    await user.type(accent, '#22c55e');
    await waitFor(() => expect(last()?.body).toMatchObject({ customDark: { accent: '#22c55e' } }));
  });

});

describe('User settings: Privacy', () => {
  it('the switch saves at once', async () => {
    const { user } = renderAt('/settings/privacy');
    const toggle = await screen.findByRole('switch', { name: /Load pictures and previews from other sites/ });
    expect(toggle).toHaveAttribute('aria-checked', 'true');
    await user.click(toggle);
    await waitFor(() => expect(last()).toEqual({ method: 'PATCH', path: 'appearance', body: { loadRemoteContent: false } }));
    expect(toggle).toHaveAttribute('aria-checked', 'false');
  });

  const replaySwitch = () => screen.findByRole('switch', { name: /Keep my voice out of replays/ });
  const sentence =
    "Semaphore Chat apps leave your voice out of replays when this is on. It can't stop someone using a changed app or another recorder.";

  it('keeps your voice out of replays, off by default', async () => {
    appearance = { ...appearance, keepVoiceOutOfReplays: false };
    const { user } = renderAt('/settings/privacy');
    const toggle = await replaySwitch();
    expect(toggle).toHaveAttribute('aria-checked', 'false');
    expect(screen.getByText(sentence)).toBeInTheDocument();
    await user.click(toggle);
    await waitFor(() => expect(last()).toEqual({ method: 'PATCH', path: 'appearance', body: { keepVoiceOutOfReplays: true } }));
    await waitFor(() => expect(screen.queryByText('Saving…')).toBeNull());
  });

  it('on a server too old for it, the switch is off and says why', async () => {
    renderAt('/settings/privacy');
    expect(await replaySwitch()).toBeDisabled();
    expect(screen.getByText('This server needs an update before you can turn this on.')).toBeInTheDocument();
  });
});

describe('User settings: Sessions', () => {
  it('lists this device apart from the others, and signs one out', async () => {
    const { user } = renderAt('/settings/sessions');
    expect(await screen.findByText('Firefox on Linux')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'This device' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Sign out of Chrome on Windows' }));
    await waitFor(() => expect(screen.queryByText('Chrome on Windows')).toBeNull());
    expect(requests).toEqual([{ method: 'DELETE', path: 'sessions/Windows', body: undefined }]);
    await waitFor(() => expect(toast()).toHaveTextContent('Signed out of Chrome on Windows'));
  });

  it('signing out of all other devices asks first', async () => {
    const { user } = renderAt('/settings/sessions');
    await user.click(await screen.findByRole('button', { name: 'Sign out of all other devices' }));
    const dialog = await screen.findByRole('dialog', { name: 'Sign out of all other devices?' });
    expect(requests).toEqual([]);
    await user.click(within(dialog).getByRole('button', { name: 'Sign out others' }));
    await waitFor(() => expect(screen.getByText('You are not signed in anywhere else.')).toBeInTheDocument());
    expect(requests).toEqual([{ method: 'DELETE', path: 'sessions', body: undefined }]);
    expect(screen.queryByRole('button', { name: 'Sign out of all other devices' })).toBeNull();
  });
});
