/**
 * Avatars stored as file ids (User.avatarUrl) must be
 * resolved through the authenticated file cache (UserAvatar /
 * AuthenticatedImage -> useAuthenticatedImage), never used as a raw
 * `<img src="<file-id>">`, which is a broken relative URL.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { screen } from '@testing-library/react';
import { renderWithProviders } from '../test-utils';

const AVATAR_FILE_ID = 'file-avatar-123';
const BLOB_URL = `blob:http://localhost/${AVATAR_FILE_ID}`;

const defaultImageImpl = (fileId: string | null | undefined) => ({
  blobUrl: fileId === AVATAR_FILE_ID ? BLOB_URL : null,
  isLoading: false,
  error: null,
});
const mockUseAuthenticatedImage = vi.fn(defaultImageImpl);

vi.mock('../../hooks/useAuthenticatedImage', () => ({
  useAuthenticatedImage: (fileId: string | null | undefined) => mockUseAuthenticatedImage(fileId),
}));

vi.mock('../../contexts/IncomingCallContext', () => ({
  useIncomingCall: () => ({
    incomingCall: {
      dmGroupId: 'dm-1',
      dmGroupName: 'Priya Diallo',
      callerName: 'Priya Diallo',
      callerAvatar: AVATAR_FILE_ID,
      startedAt: Date.now(),
    },
    showIncomingCall: vi.fn(),
    dismissCall: vi.fn(),
  }),
}));

vi.mock('../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({ state: {}, actions: { joinDmVoice: vi.fn() } }),
}));

import { IncomingCallBanner } from '../../components/DirectMessage/IncomingCallBanner';

function expectResolvedAvatar() {
  const imgs = Array.from(document.querySelectorAll('img'));
  // Never a raw file id as src
  expect(imgs.some((img) => img.getAttribute('src') === AVATAR_FILE_ID)).toBe(false);
  // The authenticated blob URL is rendered instead
  expect(imgs.some((img) => img.getAttribute('src') === BLOB_URL)).toBe(true);
  expect(mockUseAuthenticatedImage).toHaveBeenCalledWith(AVATAR_FILE_ID);
}

describe('avatars from file ids', () => {
  beforeEach(() => {
    mockUseAuthenticatedImage.mockReset();
    mockUseAuthenticatedImage.mockImplementation(defaultImageImpl);
  });

  it('IncomingCallBanner resolves the caller avatar file id', () => {
    renderWithProviders(<IncomingCallBanner />);
    expectResolvedAvatar();
  });

  it('IncomingCallBanner shows the caller initial when there is no avatar', () => {
    mockUseAuthenticatedImage.mockImplementation(() => ({ blobUrl: null, isLoading: false, error: null }));
    renderWithProviders(<IncomingCallBanner />);
    expect(document.querySelector('img')).toBeNull();
    expect(screen.getByText('P')).toBeInTheDocument();
  });
});
