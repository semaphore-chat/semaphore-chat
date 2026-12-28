/** An encrypted chat's rows as `ChatRow` draws them: never empty, marks, why unsent, and closed reactions. */
import { describe, expect, it, vi } from 'vitest';
import { screen } from '@testing-library/react';
import { renderWithProviders } from '../test-utils';
import { KitProvider } from '../../kit';
import { FileCacheProvider } from '../../contexts/AvatarCacheContext';
import { ChatRow, ChatRowContext, type ChatRowProps, type ChatRowShared } from '../../shell/lounge/screens/chat/ChatRow';
import { createEditingStore } from '../../data/chat/editingStore';
import * as words from '../../data/chat/encryptionWords';
import { e2eeChatView } from '../../stories/fixtures/e2ee';
import type { Message } from '../../types/message.type';

const noop = () => undefined;
const note = vi.fn();
const retrySend = vi.fn(async () => undefined);

const message = (more: Partial<Message> = {}) =>
  ({
    id: 'm1',
    authorId: 'them',
    directMessageGroupId: 'dm',
    sentAt: '2026-12-01T10:00:00Z',
    spans: [],
    attachments: [],
    reactions: [],
    replyCount: 0,
    ...more,
  }) as unknown as Message;

function show(row: Message, props: Partial<ChatRowProps> = {}, shared: Partial<ChatRowShared> = {}) {
  const context: ChatRowShared = {
    me: 'me',
    communityId: '',
    writable: true,
    segments: {},
    showMessage: noop,
    openPath: noop,
    opener: { open: noop, download: noop, isBusy: () => false, subscribe: () => noop },
    openActions: noop,
    pointerFirst: true,
    pickReaction: noop,
    openViewer: noop,
    showReactions: noop,
    editing: createEditingStore(),
    retrySend,
    removeFailed: noop,
    encryption: {
      name: 'Anna',
      view: e2eeChatView({ mode: 'encrypted' }),
      removing: null,
      useDevices: noop,
      startOver: noop,
      turnOn: noop,
      cancelTurn: noop,
      note,
    },
    ...shared,
  };
  return renderWithProviders(
    <FileCacheProvider>
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <ChatRowContext value={context}>
          <ChatRow
            message={row}
            index={0}
            grouped={false}
            dayShownAbove
            showDaySeparator={false}
            showUnreadDivider={false}
            isHighlighted={false}
            tabStop
            onRovingKeyDown={noop}
            onRovingFocus={noop}
            {...props}
          />
        </ChatRowContext>
      </KitProvider>
    </FileCacheProvider>,
    { withTheme: false },
  );
}

describe('a row of an encrypted chat', () => {
  it('is never empty while it is not open', () => {
    show(message({ sealedState: { state: 'waiting' } as Message['sealedState'] }));
    expect(screen.getByText(words.ENCRYPTED_MESSAGE)).toBeInTheDocument();
    expect(screen.getByText(words.NOT_OPEN_YET)).toBeInTheDocument();
  });

  it('offers another try and an explanation for one that cannot be opened', async () => {
    const { user } = show(message({ sealedState: { state: 'damaged' } as Message['sealedState'] }));
    expect(screen.getByText(words.CANT_OPEN)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: words.WHAT_HAPPENED }));
    expect(note).toHaveBeenCalledWith(words.WHY_TITLE, [words.WHY_BODY, words.whyAsk('Anna')]);
  });

  it('marks a readable message, and says more when pressed', async () => {
    const { user } = show(message({ spans: [{ type: 'PLAINTEXT', text: 'hi' }] as never }), { unencrypted: true });
    await user.click(screen.getByRole('button', { name: words.NOT_ENCRYPTED }));
    expect(note).toHaveBeenCalledWith(words.NOT_ENCRYPTED, [words.NOT_ENCRYPTED_DETAIL]);
  });

  const unsent = message({
    authorId: 'me',
    sendStatus: 'failed',
    clientNonce: 'n',
    sendBlocked: { why: 'started_over', user: 'them' } as Message['sendBlocked'],
    spans: [{ type: 'PLAINTEXT', text: 'hi' }] as never,
  });

  it('says why it was not sent, with "Send"', async () => {
    const { user } = show(unsent);
    expect(screen.getByText(words.startedOverUnsent('Anna'))).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: words.SEND }));
    expect(retrySend).toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Delete' })).toBeInTheDocument();
  });

  it('leaves the reason to the last of the rows that share it', () => {
    show(unsent, { reasonBelow: true });
    expect(screen.queryByText(words.startedOverUnsent('Anna'))).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: words.SEND })).toBeInTheDocument();
  });

  it('adds no reaction, and lets one’s own be taken back', () => {
    show(message({ reactions: [{ emoji: '👍', userIds: ['them'] }, { emoji: '🎉', userIds: ['me'] }] as never }), {}, {
      reactionsClosed: true,
    });
    expect(screen.queryByRole('button', { name: 'Add reaction' })).not.toBeInTheDocument();
    const [theirs, mine] = screen.getAllByRole('button', { pressed: false }).concat(screen.queryAllByRole('button', { pressed: true }));
    expect(theirs).toHaveAttribute('aria-disabled', 'true');
    expect(mine).not.toHaveAttribute('aria-disabled', 'true');
  });
});
