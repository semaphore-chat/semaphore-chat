/** An encrypted chat's rows as `ChatRow` draws them: never empty, marks, why unsent, and reactions. */
import { describe, expect, it, vi } from 'vitest';
import { screen } from '@testing-library/react';
import { renderWithProviders } from '../test-utils';
import { KitProvider } from '../../kit';
import { FileCacheProvider } from '../../contexts/AvatarCacheContext';
import { ChatRow, ChatRowContext, type ChatRowProps, type ChatRowShared } from '../../shell/lounge/screens/chat/ChatRow';
import { createEditingStore } from '../../data/chat/editingStore';
import { acceptRestarts, editDm, reactDm } from '../../data/chat/dmSend';
import * as words from '../../data/chat/encryptionWords';
import { e2eeChatView } from '../../stories/fixtures/e2ee';
import { MessageActionsSheet } from '../../shell/lounge/screens/chat/MessageActionsSheet';
import { ReactionPeopleSheet } from '../../shell/lounge/screens/chat/ReactionPeopleSheet';
import type { Message } from '../../types/message.type';

vi.mock('../../data/chat/dmSend', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  acceptRestarts: vi.fn(),
  editDm: vi.fn(),
  reactDm: vi.fn(async () => "Can't change your reactions here yet."),
  reactsSealed: vi.fn(() => true),
}));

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
      phase: 'listed',
      why: null,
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
    sendBlocked: { why: 'started_over', user: 'them', count: 2 } as Message['sendBlocked'],
    spans: [{ type: 'PLAINTEXT', text: 'hi' }] as never,
  });

  it('says why it was not sent, with "Send"', async () => {
    const { user } = show(unsent);
    expect(screen.getByText(words.startedOverUnsent('Anna'))).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: words.SEND }));
    expect(acceptRestarts).toHaveBeenCalledWith('n', 'them', 2);
    expect(retrySend).toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Delete' })).toBeInTheDocument();
  });

  it('leaves the reason to the last of the rows that share it', () => {
    show(unsent, { reasonBelow: true });
    expect(screen.queryByText(words.startedOverUnsent('Anna'))).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: words.SEND })).toBeInTheDocument();
  });

  it('shows sealed and readable reactions together, with its people', () => {
    show(
      message({
        sealedState: { state: 'open' } as Message['sealedState'],
        reactions: [{ emoji: '👍', userIds: ['them'] }] as never,
        openedReactions: [
          { userId: 'me', revision: 0, emoji: ['👍', '🎉'], state: 'open' },
          { userId: 'them', revision: 0, emoji: [], state: 'damaged' },
        ],
      }),
    );
    expect(screen.getByRole('button', { name: '👍 reaction, 2' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: '🎉 reaction, 1' })).toHaveAttribute('aria-pressed', 'true');
  });

  it('takes a press to the sealed way, adding or taking back by what is shown, and says why it was refused', async () => {
    const { user } = show(
      message({ openedReactions: [{ userId: 'me', revision: 0, emoji: ['🎉'], state: 'open' }] }),
    );
    await user.click(screen.getByRole('button', { name: '🎉 reaction, 1' }));
    expect(reactDm).toHaveBeenCalledWith(expect.objectContaining({ emoji: '🎉', add: false }));
    expect(await screen.findByText(words.CANT_REACT)).toBeInTheDocument();
  });

  it.each(['waiting', 'too_new', 'damaged'] as const)('offers no reaction on a message that is %s', (state) => {
    show(message({ sealedState: { state } as Message['sealedState'], reactions: [{ emoji: '👍', userIds: ['them'] }] as never }));
    expect(screen.queryByRole('button', { name: 'Add reaction' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '👍 reaction, 1' })).toHaveAttribute('aria-disabled', 'true');
  });
});

describe('an unsent row that only waits', () => {
  it('offers Delete and nothing else', () => {
    const view = e2eeChatView({ turning: 'on' });
    show(
      message({ authorId: 'me', sendStatus: 'failed', clientNonce: 'w', sendBlocked: { why: 'turning_on' }, spans: [] }),
      {},
      { encryption: { name: 'Anna', view, removing: null, phase: 'listed', why: null, useDevices: noop, startOver: noop, turnOn: noop, note } },
    );
    expect(screen.getByText(words.WAITING_FOR_ON)).toBeInTheDocument();
    const names = screen.getAllByRole('button').map((b) => b.textContent);
    expect(names).toContain('Delete');
    expect(names).not.toContain('Retry');
    expect(names).not.toContain(words.TRY_AGAIN);
    expect(names).not.toContain(words.CANCEL);
    // No error icon beside a message that only waits
    expect(screen.getByText(words.WAITING_FOR_ON).parentElement!.querySelector('svg')).toBeNull();
  });
});

describe('editing a sealed message', () => {
  const mine = () =>
    message({
      authorId: 'me',
      revision: 1,
      sealed: 'AA',
      spans: [{ type: 'PLAINTEXT', text: 'old' }] as never,
      sealedState: { state: 'open', keyRef: 'k', revision: 1, device: 'd' } as never,
    });
  const editing = () => {
    const store = createEditingStore();
    store.start('m1');
    return store;
  };

  it('saves nothing over another device’s text that it could not show', async () => {
    const row = mine();
    vi.mocked(editDm).mockReset().mockResolvedValue({
      type: 'conflict',
      error: new Error('stale'),
      stored: { ...row, revision: 2, spans: [], sealedState: { state: 'waiting' } as never },
    });
    const { user } = show(row, {}, { editing: editing() });
    const field = await screen.findByRole('textbox', { name: 'Edit message' });
    await user.clear(field);
    await user.type(field, 'mine{Enter}');
    expect(await screen.findByText(words.NEW_TEXT_NOT_OPEN)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: words.SAVE_MINE })).not.toBeInTheDocument();
    // The same field, still focused: the line under it did not mount it anew
    expect(field).toBeInTheDocument();
    expect(field).toHaveFocus();
    await user.keyboard('{Enter}');
    expect(editDm).toHaveBeenCalledTimes(1);
  });

  it('keeps the field and its focus as the text crosses the limit', async () => {
    const { user } = show(mine(), {}, { editing: editing() });
    const field = await screen.findByRole('textbox', { name: 'Edit message' });
    await user.click(field);
    await user.paste('a'.repeat(200_000));
    expect(await screen.findByText(words.TOO_LONG)).toBeInTheDocument();
    expect(field).toBeInTheDocument();
    expect(field).toHaveFocus();
  });
});

describe('a `sealed:` id on a row', () => {
  const file = (id: string) => ({ id, filename: 'notes.pdf', mimeType: 'application/pdf', fileType: 'OTHER', size: 1 });
  const row = (more: Partial<Message>) => message({ spans: [{ type: 'PLAINTEXT', text: 'hi' }] as never, ...more });
  const open = { state: 'open' } as Message['sealedState'];

  it('is a file of the open row of that message', () => {
    show(row({ sealedState: open, attachments: [file('sealed:m1:f')] as never }));
    expect(screen.getByRole('button', { name: /notes\.pdf/ })).toBeInTheDocument();
  });

  it.each([
    ['a readable row', { attachments: [file('sealed:m1:f')] }],
    ['the open row of another message', { sealedState: open, attachments: [file('sealed:other:f')] }],
  ])('is no file on %s', (_name, more) => {
    show(row(more as Partial<Message>));
    expect(screen.queryByRole('button', { name: /notes\.pdf/ })).not.toBeInTheDocument();
  });
});

describe('the sheets of a message with a sealed set', () => {
  const sealed = () => message({ openedReactions: [{ userId: 'me', revision: 0, emoji: ['👍'], state: 'open' }] });
  const inKit = (ui: React.ReactElement) =>
    renderWithProviders(
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        {ui}
      </KitProvider>,
    );

  it('who reacted lists it', async () => {
    inKit(<ReactionPeopleSheet request={{ message: sealed() }} me="me" emoji={{} as never} onDone={noop} />);
    expect(await screen.findByRole('region', { name: /👍.*, 1/ })).toBeInTheDocument();
  });

  it('the actions offer to see it, with my quick reaction pressed', async () => {
    inKit(<MessageActionsSheet message={sealed()} me="me" communityId="" onDone={noop} onEdit={noop} onShowReactions={noop} />);
    expect(await screen.findByText('See reactions')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'React with thumbs up' })).toHaveAttribute('aria-pressed', 'true');
  });
});
