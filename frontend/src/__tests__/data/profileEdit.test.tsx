import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { createTestQueryClient, createTestWrapper } from '../test-utils';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const upload = vi.hoisted(() => ({
  calls: [] as { name: string; resourceType: string }[],
  fail: false,
  failOn: null as string | null,
}));
vi.mock('../../hooks/useFileUpload', () => ({
  useFileUpload: () => ({
    uploadFile: async (file: File, options: { resourceType: string }) => {
      upload.calls.push({ name: file.name, resourceType: options.resourceType });
      if (upload.fail || upload.failOn === file.name) throw new Error('Upload failed with status 413');
      return { id: `file-${file.name}` };
    },
    isUploading: false,
    error: null,
    resetError: () => undefined,
  }),
}));

import { textChanges, useProfileEditor, validateProfile } from '../../data/profileEdit';
import { checkPicture, USER_PICTURE_MAX_BYTES } from '../../utils/pictureFile';

const API = 'http://localhost:3000/api';
const ME = {
  id: 'me-1',
  username: 'mira',
  displayName: 'Mira',
  avatarUrl: 'f-avatar',
  bannerUrl: null,
  bio: 'Hello',
  status: null,
  email: 'mira@example.com',
};

let patches: Record<string, unknown>[] = [];
let failPatch = false;
let stored: Record<string, unknown> = { ...ME };

beforeEach(() => {
  patches = [];
  failPatch = false;
  upload.calls = [];
  upload.fail = false;
  upload.failOn = null;
  stored = { ...ME };
  server.use(
    http.get(`${API}/users/profile`, () => HttpResponse.json(stored)),
    http.patch(`${API}/users/profile`, async ({ request }) => {
      const body = (await request.json()) as Record<string, unknown>;
      patches.push(body);
      if (failPatch) return HttpResponse.json({ message: 'nope' }, { status: 500 });
      stored = { ...stored, ...body, avatarUrl: body.avatar === '' ? null : (body.avatar ?? stored.avatarUrl) };
      return HttpResponse.json(stored);
    }),
  );
  vi.spyOn(URL, 'createObjectURL').mockImplementation((file) => `blob:${(file as File).name}`);
  vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
});

const image = (name: string, type = 'image/png', size = 10) => new File([new Uint8Array(size)], name, { type });

async function editor() {
  const queryClient = createTestQueryClient();
  const hook = renderHook(() => useProfileEditor(), { wrapper: createTestWrapper({ queryClient }) });
  await waitFor(() => expect(hook.result.current.saved).toBeDefined());
  return { ...hook, queryClient };
}

describe('the pure parts', () => {
  it('validates the server’s limits, trimming the name', () => {
    expect(validateProfile({ displayName: '  ', status: '', bio: '' })).toEqual({ displayName: 'Enter a display name.' });
    expect(validateProfile({ displayName: 'x'.repeat(33), status: 's'.repeat(129), bio: 'b'.repeat(501) })).toEqual({
      displayName: 'Use 32 characters or fewer.',
      status: 'Use 128 characters or fewer.',
      bio: 'Use 500 characters or fewer.',
    });
    expect(validateProfile({ displayName: ` ${'x'.repeat(32)} `, status: 's'.repeat(128), bio: 'b'.repeat(500) })).toEqual({});
  });

  it('takes the server’s picture types up to 10 MB', () => {
    expect(checkPicture({ type: 'image/webp', size: USER_PICTURE_MAX_BYTES }, USER_PICTURE_MAX_BYTES)).toBeNull();
    expect(checkPicture({ type: 'image/svg+xml', size: 1 }, USER_PICTURE_MAX_BYTES)).toBe('Pick a JPEG, PNG, GIF or WebP image.');
    expect(checkPicture({ type: 'image/png', size: USER_PICTURE_MAX_BYTES + 1 }, USER_PICTURE_MAX_BYTES)).toBe('Pick an image of 10 MB or less.');
  });

  it('sends only what changed', () => {
    const saved = { displayName: 'Mira', status: '', bio: 'Hello' };
    expect(textChanges(saved, { ...saved, displayName: ' Mira ' })).toEqual({});
    expect(textChanges(saved, { displayName: 'Mi', status: 'Busy', bio: 'Hello' })).toEqual({ displayName: 'Mi', status: 'Busy' });
  });
});

describe('useProfileEditor', () => {
  it('starts from the saved profile, clean', async () => {
    const { result } = await editor();
    expect(result.current.draft).toEqual({ displayName: 'Mira', status: '', bio: 'Hello' });
    expect(result.current.dirty).toBe(false);
    expect(result.current.saved).not.toHaveProperty('email');
  });

  it('counts changes; Reset drops them and the previews', async () => {
    const { result } = await editor();
    act(() => result.current.change('status', 'Busy'));
    act(() => void result.current.pick('banner', image('b.png')));
    expect(result.current.changes).toBe(2);
    expect(result.current.banner).toMatchObject({ kind: 'replace', previewUrl: 'blob:b.png' });
    act(() => result.current.reset());
    expect(result.current.dirty).toBe(false);
    expect(result.current.banner).toEqual({ kind: 'keep' });
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:b.png');
  });

  it('refuses a file it can’t use and changes nothing', async () => {
    const { result } = await editor();
    let problem: string | null = null;
    act(() => {
      problem = result.current.pick('avatar', image('a.svg', 'image/svg+xml'));
    });
    expect(problem).toBe('Pick a JPEG, PNG, GIF or WebP image.');
    expect(result.current.avatar).toEqual({ kind: 'keep' });
  });

  it('uploads a new banner, then saves it with the changed text in one request; the draft is clean after', async () => {
    const { result } = await editor();
    act(() => result.current.change('displayName', '  Mira K  '));
    act(() => void result.current.pick('banner', image('b.png')));
    let done = false;
    await act(async () => {
      done = await result.current.save();
    });
    expect(done).toBe(true);
    expect(upload.calls).toEqual([{ name: 'b.png', resourceType: 'USER_BANNER' }]);
    expect(patches).toEqual([{ displayName: 'Mira K', banner: 'file-b.png' }]);
    await waitFor(() => expect(result.current.draft.displayName).toBe('Mira K'));
    expect(result.current.dirty).toBe(false);
  });

  it('removes the saved avatar with an empty id; with no saved banner, Remove only drops the pick', async () => {
    const { result } = await editor();
    act(() => result.current.remove('avatar'));
    expect(result.current.avatar).toEqual({ kind: 'remove' });
    act(() => void result.current.pick('banner', image('b.png')));
    act(() => result.current.remove('banner'));
    expect(result.current.banner).toEqual({ kind: 'keep' });
    await act(async () => {
      await result.current.save();
    });
    expect(upload.calls).toEqual([]);
    expect(patches).toEqual([{ avatar: '' }]);
  });

  it('an invalid draft is not sent and shows its errors', async () => {
    const { result } = await editor();
    act(() => result.current.change('displayName', ' '));
    expect(result.current.errors).toEqual({});
    let done = true;
    await act(async () => {
      done = await result.current.save();
    });
    expect(done).toBe(false);
    expect(result.current.errors.displayName).toBe('Enter a display name.');
    expect(patches).toEqual([]);
  });

  it('a failed upload or save keeps the draft and says which', async () => {
    const { result } = await editor();
    act(() => void result.current.pick('avatar', image('a.png')));
    upload.fail = true;
    await act(async () => {
      await result.current.save();
    });
    expect(result.current.saveError).toBe("Couldn't upload your picture. Try again.");
    expect(patches).toEqual([]);
    expect(result.current.avatar.kind).toBe('replace');

    upload.fail = false;
    failPatch = true;
    await act(async () => {
      await result.current.save();
    });
    expect(result.current.saveError).toBe("Couldn't save your profile. Try again.");
    expect(result.current.dirty).toBe(true);
    act(() => result.current.change('bio', 'New'));
    expect(result.current.saveError).toBeNull();
  });

  it('a save retried after the PATCH failed does not upload the avatar again', async () => {
    const { result } = await editor();
    act(() => void result.current.pick('avatar', image('a.png')));
    failPatch = true;
    let done = true;
    await act(async () => {
      done = await result.current.save();
    });
    expect(done).toBe(false);
    expect(result.current.saveError).toBe("Couldn't save your profile. Try again.");
    expect(upload.calls).toEqual([{ name: 'a.png', resourceType: 'USER_AVATAR' }]);
    expect(patches).toEqual([{ avatar: 'file-a.png' }]);

    failPatch = false;
    await act(async () => {
      done = await result.current.save();
    });
    expect(done).toBe(true);
    expect(upload.calls).toEqual([{ name: 'a.png', resourceType: 'USER_AVATAR' }]);
    expect(patches).toEqual([{ avatar: 'file-a.png' }, { avatar: 'file-a.png' }]);
  });

  it('a retry after a failed banner upload uploads the avatar once and the banner twice', async () => {
    const { result } = await editor();
    act(() => void result.current.pick('avatar', image('a.png')));
    act(() => void result.current.pick('banner', image('b.png')));
    upload.failOn = 'b.png';
    let done = true;
    await act(async () => {
      done = await result.current.save();
    });
    expect(done).toBe(false);
    expect(result.current.saveError).toBe("Couldn't upload your picture. Try again.");
    expect(patches).toEqual([]);
    expect(upload.calls.map((call) => call.name)).toEqual(['a.png', 'b.png']);

    upload.failOn = null;
    await act(async () => {
      done = await result.current.save();
    });
    expect(done).toBe(true);
    expect(upload.calls.map((call) => call.name)).toEqual(['a.png', 'b.png', 'b.png']);
    expect(patches).toEqual([{ avatar: 'file-a.png', banner: 'file-b.png' }]);
  });

  it('a field typed back to its saved value follows the profile again', async () => {
    stored = { ...ME, status: 'A' };
    const { result, queryClient } = await editor();
    expect(result.current.draft.status).toBe('A');

    act(() => result.current.change('status', 'B'));
    act(() => result.current.change('status', 'A'));
    expect(result.current.draft.status).toBe('A');
    expect(result.current.dirty).toBe(false);

    stored = { ...stored, status: 'C' };
    await act(async () => {
      await queryClient.refetchQueries();
    });
    await waitFor(() => expect(result.current.draft.status).toBe('C'));
    expect(result.current.dirty).toBe(false);

    act(() => result.current.change('bio', 'New bio'));
    await act(async () => {
      expect(await result.current.save()).toBe(true);
    });
    expect(patches).toEqual([{ bio: 'New bio' }]);
  });
});
