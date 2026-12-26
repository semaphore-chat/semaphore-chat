import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { act, render, waitFor } from '@testing-library/react';
import { QueryClientProvider } from '@tanstack/react-query';
import { http, HttpResponse } from 'msw';
import { ACCENT_PRIMARY, nearestAccent } from '@semaphore-chat/shared';
import { server } from '../msw/server';
import { createTestQueryClient } from '../test-utils';
import { ThemeProvider, useTheme, type ThemeContextValue } from '../../contexts/ThemeContext';
import { useThemeSync } from '../../hooks/useThemeSync';
import { STORAGE_KEY } from '../../theme/constants';
import type {
  AppearanceSettingsResponseDto,
  UpdateAppearanceSettingsDto,
} from '../../api-client/types.gen';

const BASE_URL = 'http://localhost:3000';

// The generated client talks to a relative URL; point it at the MSW origin.
vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

let latest: ThemeContextValue;
let patches: UpdateAppearanceSettingsDto[];
/** The effective mode of every render in which match-system was on. */
let modesSeenWithMatchSystem: string[];

function Probe() {
  useThemeSync();
  latest = useTheme();
  if (latest.matchSystem) modesSeenWithMatchSystem.push(latest.effectiveMode);
  return null;
}

/**
 * Serve `GET /api/appearance-settings` and record every PATCH body. The server is one without themes (no `custom*`
 * fields) unless the overrides bring them.
 */
function serverAppearance(overrides: Partial<AppearanceSettingsResponseDto> = {}) {
  const appearance = {
    id: 'appearance-1',
    userId: 'user-1',
    themeMode: 'dark',
    accentColor: 'teal',
    intensity: 'minimal',
    baseColor: ACCENT_PRIMARY.teal,
    darkTheme: null,
    lightTheme: null,
    customDark: null,
    customLight: null,
    matchSystem: false,
    loadRemoteContent: true,
    createdAt: '2025-01-01T00:00:00Z',
    updatedAt: '2025-01-01T00:00:00Z',
    ...overrides,
  } as AppearanceSettingsResponseDto;
  server.use(
    http.get(`${BASE_URL}/api/appearance-settings`, () => HttpResponse.json(appearance)),
    http.patch(`${BASE_URL}/api/appearance-settings`, async ({ request }) => {
      const body = (await request.json()) as UpdateAppearanceSettingsDto;
      patches.push(body);
      return HttpResponse.json(store(appearance, body));
    }),
  );
  return appearance;
}

/** What the server does with a PATCH while no theme is set. */
function store(appearance: AppearanceSettingsResponseDto, body: UpdateAppearanceSettingsDto) {
  Object.assign(appearance, body);
  if (body.baseColor) appearance.accentColor = nearestAccent(body.baseColor);
  else if (body.accentColor) appearance.baseColor = ACCENT_PRIMARY[body.accentColor];
  return appearance;
}

function renderSync() {
  return render(
    <QueryClientProvider client={createTestQueryClient()}>
      <ThemeProvider>
        <Probe />
      </ThemeProvider>
    </QueryClientProvider>,
  );
}

/** The server wins on load: make the local settings differ so application is observable. */
async function renderWithServer() {
  localStorage.setItem(
    STORAGE_KEY,
    JSON.stringify({ mode: 'light', accentColor: 'rose', intensity: 'vibrant', baseColor: ACCENT_PRIMARY.rose }),
  );
  serverAppearance();
  const view = renderSync();
  await waitFor(() => expect(latest.settings.mode).toBe('dark'));
  return view;
}

describe('useThemeSync with the appearance fields', () => {
  beforeEach(() => {
    localStorage.clear();
    patches = [];
    modesSeenWithMatchSystem = [];
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('applies baseColor, matchSystem from the server on load', async () => {
    const matchMedia = vi.fn(() => ({
      matches: true,
      media: '(prefers-color-scheme: dark)',
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    }));
    vi.stubGlobal('matchMedia', matchMedia);

    serverAppearance({
      themeMode: 'light',
      accentColor: 'purple',
      intensity: 'balanced',
      baseColor: ACCENT_PRIMARY.purple,
      matchSystem: true,
    });
    renderSync();

    await waitFor(() => expect(latest.matchSystem).toBe(true));
    expect(latest.baseColor).toBe(ACCENT_PRIMARY.purple);
    expect(latest.settings.accentColor).toBe('purple');
    expect(latest.settings.intensity).toBe('balanced');
    // match-system is on, so the OS preference (dark) beats the server's own mode,
    // in the very render in which match-system turned on (no frame in light first).
    expect(latest.effectiveMode).toBe('dark');
    expect(modesSeenWithMatchSystem).not.toContain('light');
  });

  it('leaves the local value for every field the server sends malformed', async () => {
    localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({ mode: 'light', accentColor: 'rose', intensity: 'vibrant', baseColor: ACCENT_PRIMARY.rose }),
    );
    serverAppearance({
      // Valid, so the application is observable...
      themeMode: 'dark',
      // ...and malformed, so each must keep the local value.
      accentColor: 'chartreuse',
      intensity: 'bold',
      baseColor: 'pink',
      matchSystem: 'yes' as unknown as boolean,
    });
    renderSync();

    await waitFor(() => expect(latest.settings.mode).toBe('dark'));
    expect(latest.settings.accentColor).toBe('rose');
    expect(latest.settings.intensity).toBe('vibrant');
    expect(latest.baseColor).toBe(ACCENT_PRIMARY.rose);
    expect(latest.matchSystem).toBe(false);
  });

  it('sends no PATCH on the first load even when local storage was migrated', async () => {
    localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({ mode: 'light', accentColor: 'purple', intensity: 'vibrant' }),
    );
    serverAppearance();

    renderSync();

    await waitFor(() => expect(latest.settings.accentColor).toBe('teal'));
    expect(patches).toEqual([]);
  });

  it('PATCHes only the fields that changed', async () => {
    await renderWithServer();

    act(() => latest.setMode('light'));
    await waitFor(() => expect(patches).toHaveLength(1));
    expect(patches[0]).toEqual({ themeMode: 'light' });

    act(() => latest.setIntensity('vibrant'));
    await waitFor(() => expect(patches).toHaveLength(2));
    expect(patches[1]).toEqual({ intensity: 'vibrant' });

    act(() => latest.setMatchSystem(true));
    await waitFor(() => expect(patches).toHaveLength(3));
    expect(patches[2]).toEqual({ matchSystem: true });

    // A named accent goes out as its primary.
    act(() => latest.setAccentColor('rose'));
    await waitFor(() => expect(patches).toHaveLength(4));
    expect(patches[3]).toEqual({ baseColor: ACCENT_PRIMARY.rose });

    act(() => latest.setBaseColor('#123456'));
    await waitFor(() => expect(patches).toHaveLength(5));
    expect(patches[4]).toEqual({ baseColor: '#123456' });

    act(() => latest.setBaseColor(ACCENT_PRIMARY.lime));
    await waitFor(() => expect(patches).toHaveLength(6));
    expect(patches[5]).toEqual({ baseColor: ACCENT_PRIMARY.lime });

    // Choosing a mode explicitly overrides match-system, so both go out together.
    act(() => latest.toggleMode());
    await waitFor(() => expect(patches).toHaveLength(7));
    expect(patches[6]).toEqual({ themeMode: 'dark', matchSystem: false });
  });

  it('sends a failed change again with the next change', async () => {
    const attempts: UpdateAppearanceSettingsDto[] = [];
    const appearance = serverAppearance();
    server.use(
      http.patch(`${BASE_URL}/api/appearance-settings`, async ({ request }) => {
        const body = (await request.json()) as UpdateAppearanceSettingsDto;
        attempts.push(body);
        return attempts.length === 1
          ? new HttpResponse(null, { status: 500 })
          : HttpResponse.json(store(appearance, body));
      }),
    );
    localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({ mode: 'light', accentColor: 'teal', intensity: 'minimal', baseColor: ACCENT_PRIMARY.teal }),
    );

    renderSync();
    await waitFor(() => expect(latest.settings.mode).toBe('dark'));

    act(() => latest.setMode('light'));
    await waitFor(() => expect(attempts).toHaveLength(1));
    expect(attempts[0]).toEqual({ themeMode: 'light' });

    // The rejected request must not be counted as synced.
    act(() => latest.setIntensity('vibrant'));
    await waitFor(() => expect(attempts).toHaveLength(2));
    expect(attempts[1]).toEqual({ themeMode: 'light', intensity: 'vibrant' });

    // ...and once acknowledged, only the newest field goes out.
    act(() => latest.setBaseColor('#123456'));
    await waitFor(() => expect(attempts).toHaveLength(3));
    expect(attempts[2]).toEqual({ baseColor: '#123456' });
  });

  // A new account: Blue Hour in dark, Fresh Paint in light. An intensity picked in an app without
  // themes ends them and keeps the color the server serves.
  const BLUE_HOUR = { baseColor: '#5cb8ff', accentColor: 'cyan', intensity: 'vibrant' } as const;
  const FRESH_PAINT = { baseColor: '#1f7ae0', accentColor: 'blue', intensity: 'vibrant' } as const;

  /** Serve a new account; each PATCH waits for `gate`. */
  async function renderNewAccount(gate: () => Promise<void> = async () => {}) {
    const appearance = serverAppearance(BLUE_HOUR);
    server.use(
      http.patch(`${BASE_URL}/api/appearance-settings`, async ({ request }) => {
        const body = (await request.json()) as UpdateAppearanceSettingsDto;
        patches.push(body);
        await gate();
        if (body.themeMode) {
          Object.assign(appearance, body, body.themeMode === 'light' ? FRESH_PAINT : BLUE_HOUR);
        } else {
          store(appearance, body);
        }
        return HttpResponse.json(appearance);
      }),
    );
    renderSync();
    await waitFor(() => expect(latest.baseColor).toBe(BLUE_HOUR.baseColor));
    return appearance;
  }

  it('shows what the server serves after a mode switch, so a later pick stores what was shown', async () => {
    const appearance = await renderNewAccount();

    act(() => latest.setMode('light'));
    await waitFor(() => expect(latest.baseColor).toBe(FRESH_PAINT.baseColor));
    expect(latest.settings.accentColor).toBe('blue');
    const shown = latest.baseColor;

    act(() => latest.setIntensity('minimal'));
    await waitFor(() => expect(appearance.intensity).toBe('minimal'));
    expect(appearance.baseColor).toBe(shown);
    expect(latest.baseColor).toBe(shown);
    // Applying an answer is not a change to send back.
    expect(patches).toEqual([{ themeMode: 'light' }, { intensity: 'minimal' }]);
  });

  it('does not apply an answer that a newer change has overtaken', async () => {
    const releases: (() => void)[] = [];
    await renderNewAccount(() => new Promise<void>((resolve) => releases.push(resolve)));

    act(() => latest.setMode('light'));
    await waitFor(() => expect(releases).toHaveLength(1));
    act(() => latest.setBaseColor('#123456'));
    act(() => releases[0]());

    await waitFor(() => expect(releases).toHaveLength(2));
    expect(latest.baseColor).toBe('#123456');
    act(() => releases[1]());
    await waitFor(() => expect(patches).toHaveLength(2));
    expect(latest.baseColor).toBe('#123456');
  });
});

describe('useThemeSync with a server that has themes', () => {
  const themed = (overrides: Partial<AppearanceSettingsResponseDto> = {}) =>
    serverAppearance({ customBaseColor: ACCENT_PRIMARY.teal, customIntensity: 'minimal', ...overrides });

  async function ready(overrides: Partial<AppearanceSettingsResponseDto> = {}) {
    themed(overrides);
    renderSync();
    await waitFor(() => expect(latest.settings.themed).toBe(true));
  }

  beforeEach(() => {
    localStorage.clear();
    patches = [];
  });

  it('takes the own color from custom*, not from what older apps are served', async () => {
    await ready({ darkTheme: 'midnight', baseColor: '#1d4ed8', intensity: 'vibrant' });
    expect(latest.settings.darkTheme).toBe('midnight');
    expect(latest.baseColor).toBe(ACCENT_PRIMARY.teal);
    expect(latest.settings.intensity).toBe('minimal');
    expect(latest.settings.served).toEqual({ mode: 'dark', baseColor: '#1d4ed8', intensity: 'vibrant' });
    expect(patches).toEqual([]);
    // The theme is in storage for the next first paint.
    expect(JSON.parse(localStorage.getItem(STORAGE_KEY)!).darkTheme).toBe('midnight');
  });

  it('a tile of the other mode sends its theme and the mode', async () => {
    await ready();
    act(() => latest.pickTheme('light', 'lemonade'));
    await waitFor(() => expect(patches).toEqual([{ themeMode: 'light', lightTheme: 'lemonade' }]));
  });

  it('with Match system on a tile sets only its column', async () => {
    await ready({ matchSystem: true });
    act(() => latest.pickTheme('light', 'lemonade'));
    await waitFor(() => expect(patches).toEqual([{ lightTheme: 'lemonade' }]));
    expect(latest.settings.mode).toBe('dark');
  });

  it('a custom look goes with its theme column as null, and Reset sends both as null', async () => {
    await ready({ darkTheme: 'midnight' });
    const look = { base: '#102030', accent: '#ffcc00', tint: 4, shade: 'deep' } as const;
    act(() => latest.setCustomLook('dark', look));
    await waitFor(() => expect(patches).toEqual([{ darkTheme: null, customDark: look }]));
    await waitFor(() => expect(latest.settings.customDark).toEqual(look));
    act(() => latest.setCustomLook('dark', null));
    await waitFor(() => expect(patches[1]).toEqual({ darkTheme: null, customDark: null }));
  });

  it('a mode change sends no color', async () => {
    await ready({ darkTheme: 'midnight' });
    act(() => latest.setMode('light'));
    await waitFor(() => expect(patches).toEqual([{ themeMode: 'light' }]));
  });

  it('resync sends what a failed save left behind', async () => {
    await ready();
    server.use(
      http.patch(`${BASE_URL}/api/appearance-settings`, () => new HttpResponse(null, { status: 500 }), { once: true }),
    );
    act(() => latest.pickTheme('dark', 'ember'));
    await waitFor(() => expect(patches).toEqual([]));
    await waitFor(() => {
      act(() => latest.resync());
      expect(patches).toEqual([{ darkTheme: 'ember' }]);
    });
  });
});

describe('useThemeSync and saves that are still on their way', () => {
  const themedRow = () => ({
    customBaseColor: ACCENT_PRIMARY.teal,
    customIntensity: 'minimal' as const,
    darkTheme: null,
    lightTheme: null,
    customDark: null,
    customLight: null,
  });
  const rest = () => act(() => new Promise<void>((resolve) => setTimeout(resolve, 50)));

  beforeEach(() => {
    localStorage.clear();
    patches = [];
    modesSeenWithMatchSystem = [];
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  const tree = (client: ReturnType<typeof createTestQueryClient>, session: string | null) => (
    <QueryClientProvider client={client}>
      <ThemeProvider>
        {session === null ? null : <Probe key={session} />}
      </ThemeProvider>
    </QueryClientProvider>
  );

  /** Holds the next PATCH until `release`; later ones go to the handler before it. */
  function holdNextPatch() {
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    server.use(
      http.patch(
        `${BASE_URL}/api/appearance-settings`,
        async ({ request }) => {
          const body = (await request.json()) as UpdateAppearanceSettingsDto;
          patches.push(body);
          await gate;
          return HttpResponse.json({ ...serverRow, ...body });
        },
        { once: true },
      ),
    );
    return { release: () => release() };
  }
  let serverRow: AppearanceSettingsResponseDto;

  it.each([
    ['with another pick waiting', true],
    ['alone', false],
  ])('a settings save belongs to the session that made it (%s)', async (_name, another) => {
    serverRow = serverAppearance(themedRow());
    const client = createTestQueryClient();
    const view = render(tree(client, 'first'));
    await waitFor(() => expect(latest.settings.themed).toBe(true));
    const held = holdNextPatch();
    act(() => latest.pickTheme('dark', 'midnight'));
    await waitFor(() => expect(patches).toHaveLength(1));
    if (another) act(() => latest.pickTheme('dark', 'ember'));

    view.rerender(tree(client, null));
    client.clear();
    serverRow = serverAppearance({ ...themedRow(), darkTheme: 'chalkboard' });
    view.rerender(tree(client, 'second'));
    await waitFor(() => expect(latest.settings.darkTheme).toBe('chalkboard'));
    held.release();
    await rest();

    expect(patches).toHaveLength(1);
    expect(latest.settings.darkTheme).toBe('chalkboard');
    expect(serverRow.darkTheme).toBe('chalkboard');
  });

  it('saves a pick made right after the previous answer is drawn', async () => {
    serverRow = serverAppearance(themedRow());
    render(tree(createTestQueryClient(), 'first'));
    await waitFor(() => expect(latest.settings.themed).toBe(true));
    // The theme provider's zero-delay timers are held back, as they are by a long redraw.
    const real = globalThis.setTimeout;
    vi.stubGlobal('setTimeout', (run: () => void, ms?: number) =>
      ms === 0 && String(new Error().stack).includes('ThemeContext') ? 0 : real(run, ms),
    );
    act(() => latest.pickTheme('dark', 'midnight'));
    await waitFor(() => expect(patches).toHaveLength(1));
    await rest();
    act(() => latest.pickTheme('dark', 'ember'));
    await waitFor(() => expect(serverRow.darkTheme).toBe('ember'));
  });

  it('sends picks once a server without themes turns out to have them', async () => {
    serverRow = serverAppearance();
    const client = createTestQueryClient();
    render(tree(client, 'first'));
    await waitFor(() => expect(latest.baseColor).toBe(ACCENT_PRIMARY.teal));
    serverRow = serverAppearance(themedRow());
    await act(() => client.invalidateQueries());
    await waitFor(() => expect(latest.settings.themed).toBe(true));
    expect(patches).toEqual([]);
    act(() => latest.pickTheme('dark', 'ember'));
    await waitFor(() => expect(patches).toEqual([{ darkTheme: 'ember' }]));
  });

  it('keeps the settings object when the server answers with what is already shown', async () => {
    serverRow = serverAppearance(themedRow());
    render(tree(createTestQueryClient(), 'first'));
    await waitFor(() => expect(latest.settings.themed).toBe(true));
    const held = holdNextPatch();
    act(() => latest.pickTheme('dark', 'midnight'));
    await waitFor(() => expect(patches).toHaveLength(1));
    const shown = latest.settings;
    held.release();
    await rest();
    expect(latest.settings).toBe(shown);
  });
});
