/**
 * endLocalSession clears the shell's session state (review I5, joined with #807's teardown):
 * one clearShellSessionState call, after the per-tab drafts and before the cache clear.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act } from '@testing-library/react';
import { createTestQueryClient } from '../test-utils';
import { FIXTURES_KEY } from '../../shell/fixtureAccess';
import { takeFirstAnnouncement } from '../../shell/bannerMemory';
import { readDesktopSignInNotice, showDesktopSignInNotice } from '../../data/signInNotice';

const calls = vi.hoisted(() => [] as string[]);

vi.mock('../../utils/socketSingleton', () => ({ disconnectSocket: vi.fn() }));
vi.mock('../../shell/sessionState', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../shell/sessionState')>();
  return {
    ...actual,
    clearShellSessionState: (...args: Parameters<typeof actual.clearShellSessionState>) => {
      calls.push('clearShellSessionState');
      actual.clearShellSessionState(...args);
    },
  };
});
vi.mock('../../hooks/useComposerDraft', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../hooks/useComposerDraft')>();
  return {
    ...actual,
    clearComposerDrafts: () => {
      calls.push('clearComposerDrafts');
      actual.clearComposerDrafts();
    },
  };
});
vi.mock('../../utils/clearSessionCaches', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../utils/clearSessionCaches')>();
  return {
    ...actual,
    clearSessionCaches: (...args: Parameters<typeof actual.clearSessionCaches>) => {
      calls.push('clearSessionCaches');
      actual.clearSessionCaches(...args);
    },
  };
});

import { endLocalSession } from '../../utils/endLocalSession';

describe('endLocalSession: the new design session state', () => {
  beforeEach(() => {
    calls.length = 0;
    localStorage.clear();
    sessionStorage.clear();
  });

  it('forgets the sign-in notice, the banners heard and the fixtures asked for', () => {
    sessionStorage.setItem(FIXTURES_KEY, 'lounge');
    act(() => showDesktopSignInNotice());
    takeFirstAnnouncement('banner:heard');

    act(() => endLocalSession(createTestQueryClient()));

    expect(sessionStorage.getItem(FIXTURES_KEY)).toBeNull();
    expect(readDesktopSignInNotice()).toBe(false);
    expect(takeFirstAnnouncement('banner:heard')).toBe(true);
  });

  it('keeps the composer drafts unless the user signed out', () => {
    sessionStorage.setItem('semaphore:composerDraft:channel:c1', 'half typed');

    endLocalSession(createTestQueryClient());
    expect(sessionStorage.getItem('semaphore:composerDraft:channel:c1')).toBe('half typed');

    endLocalSession(createTestQueryClient(), { signedOut: true });
    expect(sessionStorage.getItem('semaphore:composerDraft:channel:c1')).toBeNull();
  });

  it('removes profiles kept in localStorage, and leaves other keys', () => {
    localStorage.setItem('user_u1', '{}');
    localStorage.setItem('semaphore:lastCommunityId', 'c1');
    localStorage.setItem('unrelated', 'keep');

    endLocalSession(createTestQueryClient());

    expect(localStorage.getItem('user_u1')).toBeNull();
    expect(localStorage.getItem('semaphore:lastCommunityId')).toBeNull();
    expect(localStorage.getItem('unrelated')).toBe('keep');
  });

  it('clears it once, with the per-tab state, before the cache clear', () => {
    endLocalSession(createTestQueryClient(), { signedOut: true });
    expect(calls).toEqual(['clearComposerDrafts', 'clearShellSessionState', 'clearSessionCaches']);
  });
});
