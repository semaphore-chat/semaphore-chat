/** The composer of an encrypted DM: files go into its tray, stay there under a box, and stay encrypted. */
import { createRef } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, screen } from '@testing-library/react';
import { KitProvider } from '../../../kit';
import { FileCacheProvider } from '../../../contexts/AvatarCacheContext';
import { ChatComposer } from '../../../shell/lounge/screens/chat/ChatComposer';
import { ComposerArea } from '../../../shell/lounge/screens/chat/ComposerArea';
import { isBound } from '../../../e2ee/chat/fileUpload';
import * as outbox from '../../../e2ee/chat/outbox';
import { TOO_LONG } from '../../../data/chat/encryptionWords';
import { renderWithProviders } from '../../test-utils';

const send = vi.hoisted(() => vi.fn(async (..._args: unknown[]) => {}));
vi.mock('../../../hooks/useMessageFileUpload', () => ({ useMessageFileUpload: () => ({ handleSendMessage: send }) }));
vi.mock('../../../hooks/useTypingEmitter', () => ({ useTypingEmitter: () => ({ handleKeyPress: vi.fn(), sendTypingStop: vi.fn() }) }));
vi.mock('../../../data/chat/useDmBlockedPartner', () => ({ useDmBlockedPartner: () => null }));

const inputRef = createRef<HTMLTextAreaElement>();

const composer = (box: string | null, encrypted: { label?: string } | undefined) => (
  <FileCacheProvider>
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <ComposerArea title={box} box={<p>{box}</p>} inputRef={inputRef}>
        <ChatComposer
          target={{ kind: 'dm', dmGroupId: 'dm-1' }}
          me="me"
          inputRef={inputRef}
          replyTo={null}
          onCancelReply={() => {}}
          encrypted={encrypted}
        />
      </ComposerArea>
    </KitProvider>
  </FileCacheProvider>
);

const pick = (file: File) =>
  act(async () => {
    fireEvent.change(screen.getByTestId('chat-composer-file-input'), { target: { files: [file] } });
  });
const file = () => new File(['x'], 'notes.pdf', { type: 'application/pdf' });

beforeEach(() => send.mockClear());

describe('an encrypted chat’s composer', () => {
  it('takes files and sends them', async () => {
    renderWithProviders(composer(null, { label: 'Encrypted message to Ben' }));
    expect(screen.getByRole('button', { name: /attach/i })).toBeInTheDocument();
    const picked = file();
    await pick(picked);
    expect(screen.getByRole('button', { name: 'Remove notes.pdf' })).toBeInTheDocument();
    expect(isBound(picked)).toBe(true);
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Send message' }));
    });
    expect(send).toHaveBeenCalledWith('', expect.any(Array), [picked], undefined);
    expect(screen.queryByRole('button', { name: /GIF/ })).not.toBeInTheDocument();
  });

  it('counts the files’ entries in the length check', async () => {
    const check = vi.spyOn(outbox, 'fitsEncrypted').mockImplementation((_spans, _replyTo, files) => !files?.length);
    renderWithProviders(composer(null, { label: 'Encrypted message to Ben' }));
    await pick(file());
    expect(screen.getByRole('button', { name: 'Send message' })).toHaveAttribute('aria-disabled', 'true');
    expect(screen.getByText(TOO_LONG)).toBeInTheDocument();
    expect(send).not.toHaveBeenCalled();
    check.mockRestore();
  });

  it('keeps its tray while a box stands in its place', async () => {
    const view = renderWithProviders(composer(null, { label: 'Encrypted message to Ben' }));
    const picked = file();
    await pick(picked);
    view.rerender(composer('Encryption was turned off', { label: 'Encrypted message to Ben' }));
    expect(screen.getByText('Encryption was turned off')).toBeInTheDocument();
    // "Write without encryption": the chat is readable, the file still goes encrypted
    view.rerender(composer(null, undefined));
    expect(screen.getByRole('button', { name: 'Remove notes.pdf' })).toBeInTheDocument();
    expect(isBound(picked)).toBe(true);
  });

  it('binds nothing of a readable chat, or of one only being turned on', async () => {
    const view = renderWithProviders(composer(null, undefined));
    const readable = file();
    await pick(readable);
    view.rerender(composer(null, {}));
    expect(isBound(readable)).toBe(false);
  });
});
