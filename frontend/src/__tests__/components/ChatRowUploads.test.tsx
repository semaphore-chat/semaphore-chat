/** The new design's upload tiles offer Remove only where it does something. */
import { describe, it, expect, afterEach } from 'vitest';
import { screen } from '@testing-library/react';
import { KitProvider } from '../../kit';
import { Uploads } from '../../shell/lounge/screens/chat/ChatRow';
import { setPendingUpload, resetPendingUploadsForTests, type PendingFileStatus } from '../../utils/pendingUploadStore';
import { createMessage, renderWithProviders } from '../test-utils';

const show = (status: PendingFileStatus) => {
  setPendingUpload({
    clientId: 'pending-1',
    messageId: 'm1',
    hasText: true,
    files: [
      {
        localId: 'f0', file: new File(['x'], 'a.pdf'), name: 'a.pdf', size: 1, mimeType: 'application/pdf',
        previewUrl: null, status, progress: 1, fileId: null, error: null,
      },
    ],
  });
  renderWithProviders(<KitProvider base="#8E75FF" mode="dark" intensity="minimal"><Uploads message={createMessage({ id: 'm1' })} /></KitProvider>);
};

describe('upload tiles', () => {
  afterEach(() => resetPendingUploadsForTests());

  it.each(['failed', 'uploading'] as const)('offers Remove for a %s file', (status) => {
    show(status);
    expect(screen.getByRole('button', { name: /remove|cancel/i })).toBeInTheDocument();
  });

  it.each(['waiting', 'attaching'] as const)('offers no Remove for a %s file', (status) => {
    show(status);
    expect(screen.queryByRole('button', { name: /remove|cancel/i })).not.toBeInTheDocument();
  });
});
