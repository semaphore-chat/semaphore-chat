/**
 * The upload hook keeps the server's status and reason on a rejected upload, so the screens that explain a failed
 * sound or emoji upload can show what the server said instead of a generic "Try again".
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { FileUploadError, useFileUpload } from '../../hooks/useFileUpload';

vi.mock('../../utils/tokenService', () => ({ getAccessToken: () => 'token' }));

const clip = new File(['mp3'], 'clip.mp3', { type: 'audio/mpeg' });

const upload = async (): Promise<unknown> => {
  const { result } = renderHook(() => useFileUpload());
  let error: unknown;
  await act(async () => {
    error = await result.current
      .uploadFile(clip, { resourceType: 'SOUNDBOARD_SOUND', resourceId: 'c-1' })
      .catch((failure: unknown) => failure);
  });
  return error;
};

describe('useFileUpload', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("keeps the server's status and message", async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue({
        ok: false,
        status: 400,
        json: async () => ({ statusCode: 400, message: 'The sound is 40 seconds long.' }),
      }),
    );
    const error = await upload();
    expect(error).toBeInstanceOf(FileUploadError);
    expect(error).toMatchObject({ statusCode: 400, serverMessage: 'The sound is 40 seconds long.' });
  });

  it('keeps no server message when the response carries none, and falls back to the status', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue({ ok: false, status: 500, json: async () => ({}) }),
    );
    const error = await upload();
    expect(error).toBeInstanceOf(FileUploadError);
    expect(error).toMatchObject({ statusCode: 500, serverMessage: null });
    expect((error as Error).message).toBe('Upload failed with status 500');
  });
});
