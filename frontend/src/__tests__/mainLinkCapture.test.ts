/** The page's start takes a sign-in code's secret out of the address bar (main.tsx), before the router exists. */
import { afterAll, describe, expect, it, vi } from 'vitest';
import { openedLink } from '../utils/signInLink';

vi.mock('react-dom/client', () => ({ createRoot: vi.fn(() => ({ render: vi.fn() })) }));
vi.mock('../App.tsx', () => ({ default: () => null }));
vi.mock('../api-client-config', () => ({ configureApiClient: vi.fn() }));
vi.mock('../utils/serverSignOut', () => ({ settleOwedServerSignOut: vi.fn(async () => true) }));
vi.mock('../utils/installPrompt', () => ({}));
vi.mock('../utils/swUpdate', () => ({ startServiceWorker: vi.fn() }));
vi.mock('virtual:pwa-register', () => ({ registerSW: vi.fn() }));
vi.mock('../shell/loungeRootChunk', () => ({ loadLoungeRoot: vi.fn(async () => ({})) }));
vi.mock('../utils/firstPopState', () => ({ installFirstPopState: vi.fn() }));

const SECRET = 'S3cr3t_-'.padEnd(43, 'x');

afterAll(() => window.history.replaceState(null, '', '/'));

describe('main', () => {
  it('cleans the address bar of a code opened with the page', async () => {
    window.history.replaceState(null, '', `/#/link?v=1&s=${SECRET}`);
    await import('../main.tsx');
    expect(window.location.hash).toBe('#/link');
    expect(openedLink()).toEqual({ kind: 'ok', secret: SECRET });
  });
});
