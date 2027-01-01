/** The tiles under my own message while its files are sealed, and after. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import { KitProvider } from '../../kit';
import { sealedFileId } from '../../e2ee/chat/files';
import { Uploads } from '../../shell/lounge/screens/chat/ChatRow';
import type { Message } from '../../types/message.type';
import { resetPendingUploadsForTests, setPendingUpload, type PendingFile } from '../../utils/pendingUploadStore';

const start = vi.hoisted(() => vi.fn());
vi.mock('../../utils/attachmentSend', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  startAttachmentUploads: start,
}));

const ready: PendingFile = {
  localId: 'f0',
  file: new File(['x'], 'notes.pdf'),
  name: 'notes.pdf',
  size: 1,
  mimeType: 'application/pdf',
  previewUrl: null,
  status: 'ready',
  progress: 1,
  fileId: 'upload-1',
  error: null,
};

function show(message: Partial<Message>, file: Partial<PendingFile> = {}) {
  setPendingUpload({ clientId: 'pending-1', messageId: null, hasText: true, sealed: true, files: [{ ...ready, ...file }] });
  render(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <Uploads message={{ id: 'pending-1', clientId: 'pending-1', attachments: [], ...message } as Message} />
    </KitProvider>,
  );
}

afterEach(resetPendingUploadsForTests);

describe('the uploads of an encrypted message', () => {
  it('has a bar while its message waits for the other files', () => {
    show({ sendStatus: 'pending' });
    expect(screen.getByRole('progressbar')).toBeInTheDocument();
  });

  it.each(['ready', 'waiting'] as const)('has no bar under a message that was not sent (%s)', (status) => {
    show({ sendStatus: 'failed' }, { status });
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Remove notes.pdf' })).toBeInTheDocument();
  });

  it.each([
    ['sealed', { sealed: 'bytes' }, true],
    ['readable', {}, false],
  ])('tells the sender that the stored row is %s', (_name, message, sealed) => {
    show({ id: 'msg-1', clientId: 'pending-1', ...message });
    expect(start).toHaveBeenCalledWith('pending-1', 'msg-1', sealed);
  });

  it('drops the tile once the message itself shows the file', () => {
    show({ id: 'msg-1', attachments: [{ id: sealedFileId('msg-1', 'upload-1') }] as Message['attachments'] });
    expect(screen.queryByText('notes.pdf')).not.toBeInTheDocument();
  });
});
