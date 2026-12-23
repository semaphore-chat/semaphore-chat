/**
 * Clip and replay downloads, the image/sound upload and the debug panel, when
 * the access token has just expired: one refresh, then the request again.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import type { ReactNode } from 'react';
import { act, renderHook, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { useClipActions, type Clip } from '../../data/clips';
import { useReplayCapture } from '../../data/replayCapture';
import { useDebugStatus } from '../../hooks/useDebugPanel';
import { useFileUpload } from '../../hooks/useFileUpload';
import { showNotice } from '../../contexts/noticeChannel';
import { downloadBlob } from '../../utils/format';
import {
  expiringServer,
  refreshIsRefused,
  refreshIsSlow,
  refreshSucceeds,
  signInWithExpiredToken,
} from '../test-utils/sessionFakes';

vi.mock('../../utils/logger', () => ({
  logger: { warn: vi.fn(), error: vi.fn(), dev: vi.fn(), info: vi.fn(), debug: vi.fn() },
}));
vi.mock('../../contexts/noticeChannel', () => ({ showNotice: vi.fn() }));
vi.mock('../../utils/format', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../utils/format')>()),
  downloadBlob: vi.fn(),
}));

function wrapper({ children }: { children: ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
}

const clip = { id: 'c1', filename: 'match.mp4', downloadUrl: '/livekit/clips/c1/download' } as Clip;

beforeEach(() => {
  localStorage.clear();
  vi.mocked(showNotice).mockClear();
  vi.mocked(downloadBlob).mockClear();
  URL.createObjectURL = vi.fn(() => 'blob:x');
  URL.revokeObjectURL = vi.fn();
  signInWithExpiredToken();
});
afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe('clip download', () => {
  const run = async () => {
    const clicked: string[] = [];
    vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) {
      clicked.push(this.download);
    });
    const { result } = renderHook(() => useClipActions(), { wrapper });
    await act(() => result.current.download(clip));
    return clicked;
  };

  it('saves the file under its name after a refresh', async () => {
    expiringServer();
    refreshSucceeds();
    expect(await run()).toEqual(['match.mp4']);
    expect(showNotice).not.toHaveBeenCalled();
  });

  it('says so in words when the refresh is refused', async () => {
    expiringServer();
    refreshIsRefused();
    expect(await run()).toEqual([]);
    expect(showNotice).toHaveBeenCalledWith('Failed to download clip', 'error');
  });
});

describe('replay download', () => {
  const open = () => {
    const onClose = vi.fn();
    const hook = renderHook(
      ({ isOpen }) => useReplayCapture({ open: isOpen, communityId: undefined, onClose }),
      { wrapper, initialProps: { isOpen: true } },
    );
    act(() => hook.result.current.setDestination('download'));
    return { ...hook, onClose };
  };
  const video = () => new Response('video', { headers: { 'Content-Type': 'video/webm' } });

  it('downloads the file, typed by the response, after a refresh', async () => {
    expiringServer(video);
    refreshSucceeds();
    const { result, onClose } = open();
    await act(() => result.current.capture());
    expect(downloadBlob).toHaveBeenCalledWith('blob:x', expect.stringMatching(/^replay-\d+\.webm$/));
    expect(onClose).toHaveBeenCalled();
  });

  it('keeps the busy retry after a refresh', async () => {
    let answers = 0;
    const server = expiringServer(() =>
      answers++ === 0 ? new Response(null, { status: 503, headers: { 'Retry-After': '1' } }) : video(),
    );
    refreshSucceeds();
    const { result } = open();
    await act(() => result.current.capture());
    expect(server).toHaveBeenCalledTimes(3);
    expect(downloadBlob).toHaveBeenCalled();
  });

  it('says so in words when the refresh is refused', async () => {
    expiringServer(video);
    refreshIsRefused();
    const { result } = open();
    await act(() => result.current.capture());
    expect(downloadBlob).not.toHaveBeenCalled();
    expect(showNotice).toHaveBeenCalledWith('Failed to download replay clip', 'error');
  });

  it('saves and reports nothing when the dialog closes during the refresh', async () => {
    const server = expiringServer(video);
    const refresh = refreshIsSlow();
    const { result, rerender, onClose } = open();
    let capture = Promise.resolve();
    act(() => {
      capture = result.current.capture();
    });
    await waitFor(() => expect(refresh.post).toHaveBeenCalled());
    rerender({ isOpen: false });
    await act(() => capture);
    await act(async () => refresh.finish());
    expect(server).toHaveBeenCalledTimes(1);
    expect(downloadBlob).not.toHaveBeenCalled();
    expect(showNotice).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  });
});

describe('image and sound upload', () => {
  const file = new File(['png'], 'a.png', { type: 'image/png' });
  const upload = async () => {
    const { result } = renderHook(() => useFileUpload());
    let outcome: unknown;
    await act(async () => {
      outcome = await result.current
        .uploadFile(file, { resourceType: 'USER_AVATAR' })
        .catch((error: unknown) => error);
    });
    return outcome;
  };

  it('sends the same form again after a refresh', async () => {
    const server = expiringServer(() => new Response(JSON.stringify({ id: 'f1' })));
    refreshSucceeds();
    expect(await upload()).toEqual({ id: 'f1' });
    expect(server).toHaveBeenCalledTimes(2);
    expect(server.mock.calls[1][1]?.body).toBe(server.mock.calls[0][1]?.body);
    expect(server.mock.calls[1][1]?.method).toBe('POST');
  });

  it('fails after one send when the refresh is refused', async () => {
    const server = expiringServer();
    refreshIsRefused();
    expect(await upload()).toMatchObject({ statusCode: 401 });
    expect(server).toHaveBeenCalledTimes(1);
  });
});

describe('debug panel', () => {
  it('reads the status after a refresh', async () => {
    expiringServer(() => new Response(JSON.stringify({ enabled: true })));
    refreshSucceeds();
    const { result } = renderHook(() => useDebugStatus(), { wrapper });
    await waitFor(() => expect(result.current.isEnabled).toBe(true));
  });

  it('is unavailable when the refresh is refused', async () => {
    expiringServer();
    refreshIsRefused();
    const { result } = renderHook(() => useDebugStatus(), { wrapper });
    await waitFor(() => expect(result.current.isUnavailable).toBe(true));
  });
});
