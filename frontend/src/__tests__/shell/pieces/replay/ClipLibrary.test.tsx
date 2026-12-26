/**
 * The shell's clip library (on `useClips`): your own clips and another person's public ones, their states, and
 * visibility and delete. Nothing of a video is asked for before Play.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { delay, http, HttpResponse } from 'msw';
import { server } from '../../../msw/server';
import { ClipLibrary } from '../../../../shell/lounge/pieces/replay/ClipLibrary';
import type { ClipResponseDto } from '../../../../api-client/types.gen';
import { defaultClipName } from '../../../../data/clips';
import { API, renderInKit } from './replaySetup';
import type { CommunityResponseDto } from '../../../../api-client/types.gen';

vi.mock('../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
// The file cache fetches a thumbnail only with a session.
vi.mock('../../../../utils/tokenService', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  getAccessToken: () => 'access-token',
}));
const videoUrls = vi.hoisted(() => ({ asked: [] as string[] }));
vi.mock('../../../../hooks/useVideoUrl', () => ({
  useVideoUrl: (fileId: string | null) => {
    if (fileId) videoUrls.asked.push(fileId);
    return fileId ? `blob:http://localhost/${fileId}` : null;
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
  name: 'raid-boss.mp4',
  hasThumbnail: false,
  hasVoices: false,
  ...overrides,
});

const serveOwn = (clips: ClipResponseDto[]) => server.use(http.get(`${API}/livekit/clips`, () => HttpResponse.json(clips)));

beforeEach(() => {
  videoUrls.asked = [];
  // The share dialog lists the user's communities.
  server.use(http.get(`${API}/community/mine`, () => HttpResponse.json<CommunityResponseDto[]>([])));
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

  it('shows nothing at all, heading included, while loading or for a person with no public clips', async () => {
    let asked = false;
    server.use(
      http.get(`${API}/livekit/clips/user/:userId`, async () => {
        await delay(20);
        asked = true;
        return HttpResponse.json([]);
      }),
    );
    renderInKit(<ClipLibrary userId="them" own={false} heading={<h3>Public clips</h3>} />);
    expect(screen.queryByText('Public clips')).not.toBeInTheDocument();
    expect(screen.queryByRole('status', { name: 'Loading clips' })).not.toBeInTheDocument();
    await waitFor(() => expect(asked).toBe(true));
    await delay(20);
    expect(screen.queryByText('Public clips')).not.toBeInTheDocument();
    expect(screen.queryByText(/No clips yet|no public clips/)).not.toBeInTheDocument();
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

describe('clip names and pictures', () => {
  it('calls an unnamed clip by the time it was captured', async () => {
    serveOwn([clip({ name: null })]);
    renderInKit(<ClipLibrary userId="me" own />);
    const title = defaultClipName(new Date('2025-04-05T15:30:00Z'));
    expect(await screen.findByText(title)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: `Download ${title}` })).toBeInTheDocument();
  });

  it('renames a clip, and an emptied name takes the default', async () => {
    const sent: unknown[] = [];
    serveOwn([clip()]);
    server.use(
      http.put(`${API}/livekit/clips/clip-1`, async ({ request }) => {
        sent.push(await request.json());
        return HttpResponse.json(clip());
      }),
    );
    const { user } = renderInKit(<ClipLibrary userId="me" own />);
    await user.click(await screen.findByRole('button', { name: 'Rename raid-boss.mp4' }));
    const field = screen.getByRole('textbox', { name: 'Clip name' });
    expect(field).toHaveValue('raid-boss.mp4');
    await user.clear(field);
    await user.type(field, 'Top of the mountain');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(sent).toEqual([{ name: 'Top of the mountain' }]));
    await waitFor(() => expect(screen.queryByRole('textbox', { name: 'Clip name' })).not.toBeInTheDocument());

    await user.click(screen.getByRole('button', { name: 'Rename raid-boss.mp4' }));
    await user.clear(screen.getByRole('textbox', { name: 'Clip name' }));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(sent[1]).toEqual({ name: defaultClipName(new Date('2025-04-05T15:30:00Z')) }));
  });

  it('says why a rename failed and keeps the dialog', async () => {
    serveOwn([clip()]);
    server.use(http.put(`${API}/livekit/clips/clip-1`, () => HttpResponse.json({ message: 'name must not be empty' }, { status: 400 })));
    const { user } = renderInKit(<ClipLibrary userId="me" own />);
    await user.click(await screen.findByRole('button', { name: 'Rename raid-boss.mp4' }));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('name must not be empty')).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: 'Clip name' })).toBeInTheDocument();
  });

  it('opens a rename with the clip’s name, whatever was typed or refused before', async () => {
    serveOwn([clip()]);
    server.use(http.put(`${API}/livekit/clips/:id`, () => HttpResponse.json({ message: 'Not that one' }, { status: 400 })));
    const { user } = renderInKit(<ClipLibrary userId="me" own />);
    await user.click(await screen.findByRole('button', { name: 'Rename raid-boss.mp4' }));
    await user.type(screen.getByRole('textbox', { name: 'Clip name' }), ' draft');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Not that one')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await user.click(screen.getByRole('button', { name: 'Rename raid-boss.mp4' }));
    expect(screen.getByRole('textbox', { name: 'Clip name' })).toHaveValue('raid-boss.mp4');
    expect(screen.queryByText('Not that one')).not.toBeInTheDocument();
  });

  it('leaves another clip’s rename open when an earlier save ends', async () => {
    serveOwn([clip(), clip({ id: 'clip-2', fileId: 'file-2', name: 'second' })]);
    let answer: () => void = () => {};
    const held = new Promise<void>((resolve) => (answer = resolve));
    let answered = false;
    server.use(
      http.put(`${API}/livekit/clips/clip-1`, async () => {
        await held;
        answered = true;
        return HttpResponse.json(clip());
      }),
    );
    const { user } = renderInKit(<ClipLibrary userId="me" own />);
    await user.click(await screen.findByRole('button', { name: 'Rename raid-boss.mp4' }));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await user.click(screen.getByRole('button', { name: 'Rename second' }));
    answer();
    await waitFor(() => expect(answered).toBe(true));
    await delay(50);
    expect(screen.getByRole('textbox', { name: 'Clip name' })).toHaveValue('second');
  });

  it('asks for a picture only for a clip that has one', async () => {
    const asked: string[] = [];
    server.use(
      http.get(`${API}/file/:id/thumbnail`, ({ params }) => {
        asked.push(String(params.id));
        return HttpResponse.arrayBuffer(new ArrayBuffer(4), { headers: { 'Content-Type': 'image/jpeg' } });
      }),
    );
    serveOwn([clip({ hasThumbnail: true }), clip({ id: 'clip-2', fileId: 'file-2' })]);
    const { container } = renderInKit(<ClipLibrary userId="me" own />);
    await waitFor(() => expect(container.querySelector('button img')).not.toBeNull());
    expect(asked).toEqual(['file-1']);
    expect(videoUrls.asked).toEqual([]);
  });
});
