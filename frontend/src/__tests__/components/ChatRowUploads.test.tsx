/** The shell's upload tiles offer Remove only where it does something. */
import { describe, it, expect, afterEach } from 'vitest';
import { screen } from '@testing-library/react';
import { KitProvider } from '../../kit';
import { Uploads } from '../../shell/lounge/screens/chat/ChatRow';
import { setPendingUpload, resetPendingUploadsForTests, type PendingFile, type PendingFileStatus } from '../../utils/pendingUploadStore';
import { createMessage, renderWithProviders } from '../test-utils';
import * as words from '../../data/chat/encryptionWords';

const show = (status: PendingFileStatus, more: Partial<PendingFile> = {}, sealed = false) => {
  setPendingUpload({
    clientId: 'pending-1',
    messageId: sealed ? null : 'm1',
    hasText: true,
    sealed,
    files: [
      {
        localId: 'f0', file: new File(['x'], 'a.pdf'), name: 'a.pdf', size: 1, mimeType: 'application/pdf',
        previewUrl: null, status, progress: 1, fileId: null, error: null, ...more,
      },
    ],
  });
  renderWithProviders(<KitProvider base="#8E75FF" mode="dark" intensity="minimal"><Uploads message={createMessage({ id: 'm1', clientId: sealed ? 'pending-1' : undefined })} /></KitProvider>);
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

describe('upload tiles of an encrypted chat', () => {
  afterEach(() => resetPendingUploadsForTests());
  const remove = () => screen.queryByRole('button', { name: /remove/i });

  it('says it is encrypting, with no bar, and can be canceled', () => {
    show('encrypting', {}, true);
    expect(screen.getByText(words.ENCRYPTING)).toBeInTheDocument();
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument();
    expect(remove()).toBeInTheDocument();
  });

  it.each(['waiting', 'uploading', 'ready'] as const)('offers Remove for a %s file: no message is there yet', (status) => {
    show(status, {}, true);
    expect(remove()).toBeInTheDocument();
  });

  it('shows words of its own as they are, with Retry', () => {
    show('failed', { error: words.FILE_CHAT_ENCRYPTED, errorKind: 'plain' });
    expect(screen.getByText(words.FILE_CHAT_ENCRYPTED)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /retry/i })).toBeInTheDocument();
  });

  it('offers no Retry for a file that can no longer be read', () => {
    show('failed', { error: words.FILE_UNREADABLE, errorKind: 'gone' }, true);
    expect(screen.getByText(words.FILE_UNREADABLE)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /retry/i })).not.toBeInTheDocument();
    expect(remove()).toBeInTheDocument();
  });
});
