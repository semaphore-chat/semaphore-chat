/**
 * The new design's clip library (on `useClips`): your own clips and another person's public ones, their states, and
 * visibility and delete. Nothing of a video is asked for before Play.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { delay, http, HttpResponse } from 'msw';
import { server } from '../../../msw/server';
import { ClipLibrary } from '../../../../shell/lounge/pieces/replay/ClipLibrary';
import type { ClipResponseDto } from '../../../../api-client/types.gen';
import { API, renderInKit } from './replaySetup';

vi.mock('../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
const videoUrls = vi.hoisted(() => ({ asked: [] as string[] }));
vi.mock('../../../../hooks/useVideoUrl', () => ({
  useVideoUrl: (fileId: string | null) => {
    if (fileId) videoUrls.asked.push(fileId);
    return { url: fileId ? `blob:http://localhost/${fileId}` : null, isLoading: false, refresh: vi.fn() };
  },
}));

const clip = (overrides: Partial<ClipResponseDto> = {}): ClipResponseDto => ({
  id: 'clip-1',
  fileId: 'file-1',
  channelId: null,
  durationSeconds: 65,
  isPublic: false,
  capturedAt: '2025-04-05T15:30:00Z',
  downloadUrl: '/file/file-1',
  sizeBytes: 2048,
  filename: 'raid-boss.mp4',
  ...overrides,
});

const serveOwn = (clips: ClipResponseDto[]) => server.use(http.get(`${API}/livekit/clips`, () => HttpResponse.json(clips)));

beforeEach(() => {
  videoUrls.asked = [];
});

describe('ClipLibrary (new design)', () => {
  it('shows a placeholder while loading, and says an empty library is empty', async () => {
    server.use(
      http.get(`${API}/livekit/clips`, async () => {
        await delay(20);
        return HttpResponse.json([]);
      }),
    );
    renderInKit(<ClipLibrary userId="me" own />);
    expect(screen.getByRole('status', { name: 'Loading clips' })).toBeInTheDocument();
    expect(await screen.findByText('No clips yet')).toBeInTheDocument();
    expect(screen.getByText(/Capture a replay while screen sharing/)).toBeInTheDocument();
  });

  it('offers a retry when loading fails', async () => {
    server.use(http.get(`${API}/livekit/clips`, () => HttpResponse.json({}, { status: 500 })));
    const { user } = renderInKit(<ClipLibrary userId="me" own />);
    expect(await screen.findByText('Failed to load clips')).toBeInTheDocument();
    serveOwn([clip()]);
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('raid-boss.mp4')).toBeInTheDocument();
  });

  it('asks for the video only on Play', async () => {
    serveOwn([clip()]);
    const { user, container } = renderInKit(<ClipLibrary userId="me" own />);
    expect(await screen.findByText('1m 5s · 2 KB')).toBeInTheDocument();
    expect(videoUrls.asked).toEqual([]);
    expect(container.querySelector('video')).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Play video raid-boss.mp4' }));
    expect(container.querySelector('video')?.getAttribute('src')).toBe('blob:http://localhost/file-1');
  });

  it("another person's clips are play and download only", async () => {
    server.use(http.get(`${API}/livekit/clips/user/:userId`, () => HttpResponse.json([clip({ isPublic: true })])));
    renderInKit(<ClipLibrary userId="them" own={false} />);
    expect(await screen.findByText('1 public clip')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Download raid-boss.mp4' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Share raid-boss.mp4' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete raid-boss.mp4' })).not.toBeInTheDocument();
    expect(screen.queryByRole('switch')).not.toBeInTheDocument();
  });

  it('says a person has no public clips', async () => {
    server.use(http.get(`${API}/livekit/clips/user/:userId`, () => HttpResponse.json([])));
    renderInKit(<ClipLibrary userId="them" own={false} />);
    expect(await screen.findByText('This user has no public clips to show.')).toBeInTheDocument();
  });

  it('makes a clip public', async () => {
    let body: unknown;
    serveOwn([clip()]);
    server.use(
      http.put(`${API}/livekit/clips/:id`, async ({ request }) => {
        body = await request.json();
        return HttpResponse.json(clip({ isPublic: true }));
      }),
    );
    const { user } = renderInKit(<ClipLibrary userId="me" own />);
    await user.click(await screen.findByRole('switch', { name: 'Visible on profile' }));
    expect(await screen.findByText('Clip is now visible on your profile')).toBeInTheDocument();
    expect(body).toEqual({ isPublic: true });
  });

  it('deletes only after the question, and keeps the dialog on a failure', async () => {
    const deleted: string[] = [];
    let fail = true;
    serveOwn([clip()]);
    server.use(
      http.delete(`${API}/livekit/clips/:id`, ({ params }) => {
        if (fail) return HttpResponse.json({ message: 'no' }, { status: 500 });
        deleted.push(String(params.id));
        return HttpResponse.json({ success: true });
      }),
    );
    const { user } = renderInKit(<ClipLibrary userId="me" own />);
    await user.click(await screen.findByRole('button', { name: 'Delete raid-boss.mp4' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete Clip' });
    expect(deleted).toEqual([]);
    await user.click(within(dialog).getByRole('button', { name: 'Delete' }));
    expect(await within(dialog).findByText("Couldn't delete the clip. Try again.")).toBeInTheDocument();
    fail = false;
    await user.click(within(dialog).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(deleted).toEqual(['clip-1']));
    expect(await screen.findByText('Clip deleted')).toBeInTheDocument();
  });

  it('shares a clip to a DM', async () => {
    let body: unknown;
    serveOwn([clip()]);
    server.use(
      http.get(`${API}/direct-messages`, () =>
        HttpResponse.json([{ id: 'dm-1', members: [{ user: { username: 'aiko' } }] }]),
      ),
      http.post(`${API}/livekit/clips/:id/share`, async ({ request }) => {
        body = await request.json();
        return HttpResponse.json({ messageId: 'm-1' });
      }),
    );
    const { user } = renderInKit(<ClipLibrary userId="me" own />);
    await user.click(await screen.findByRole('button', { name: 'Share raid-boss.mp4' }));
    await user.click(await screen.findByRole('radio', { name: 'Share to DM' }));
    await user.click(screen.getByRole('combobox', { name: 'Select DM' }));
    await user.click(await screen.findByRole('option', { name: 'aiko' }));
    await user.click(screen.getByRole('button', { name: 'Share' }));
    expect(await screen.findByText('Clip shared successfully')).toBeInTheDocument();
    expect(body).toEqual({ destination: 'dm', targetDirectMessageGroupId: 'dm-1' });
  });
});
