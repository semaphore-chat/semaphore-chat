/**
 * The chat's message list: the shared scroll machine (`features/chat/MessageListCore`, the same one the old chat
 * uses) with kit rows. `renderRow` hands each row only scalars from the core's context (never the context
 * object), so `ChatRow`'s memo holds. Escape on a row moves focus to the composer's field.
 */
import { useCallback, useMemo, type JSX, type ReactNode } from 'react';
import MessageListCore, { type MessageRowContext } from '../../../../features/chat/MessageListCore';
import type { Conversation } from '../../../../data/chat/useConversation';
import type { Message } from '../../../../types/message.type';
import { renderPageFailed } from './pageFailed';
import { ChatRow } from './ChatRow';
import type { PlacedLines } from '../../../../data/chat/encryptionModel';
import { EncryptionLine, type LineReader } from './EncryptionLine';
import { NOT_ENCRYPTED_DAY } from '../../../../data/chat/encryptionWords';
import type { SeenBy } from '../../../../data/chat/seenBy';

export function ChatList({
  conversation,
  onEscapeToInput,
  seen = null,
  lines,
  lineReader,
  tail,
  fromRemoved,
}: {
  conversation: Conversation;
  onEscapeToInput?: () => void;
  /** A DM's "Seen by" (channels have none). */
  seen?: SeenBy | null;
  /** An encrypted DM's on and off lines, where they stand among the rows. */
  lines?: PlacedLines;
  lineReader?: LineReader;
  /** Under the newest row, after its lines. */
  tail?: ReactNode;
  /** The rows that read "Sent from a removed device". */
  fromRemoved?: ReadonlySet<string>;
}): JSX.Element {
  const newest = conversation.orderedMessages[conversation.orderedMessages.length - 1]?.id;
  const rows = conversation.orderedMessages;
  // What one row says of another: quoted originals, and unsent rows that share a reason
  const { byId, reasonBelow } = useMemo(() => {
    const byId = new Map<string, Message>();
    const last = new Map<string, string>();
    const reasonOf = (row: Message) =>
      row.sendStatus === 'failed' && row.sendBlocked
        ? `${row.sendBlocked.why} ${'user' in row.sendBlocked ? row.sendBlocked.user : ''}`
        : null;
    for (const row of rows) {
      byId.set(row.id, row);
      const reason = reasonOf(row);
      if (reason) last.set(reason, row.id);
    }
    const reasonBelow = new Set(
      rows.filter((row) => reasonOf(row) !== null && last.get(reasonOf(row)!) !== row.id).map((row) => row.id),
    );
    return { byId, reasonBelow };
  }, [rows]);
  /** What an encrypted chat puts around a row. */
  const encryptionRow = (id: string, last: boolean) => {
    if (!lines || !lineReader) return {};
    const reply = byId.get(id)?.replyTo;
    const above = lines.before.get(id);
    const below = last ? lines.after : [];
    const draw = (list: typeof below) =>
      list.map((line) => <EncryptionLine key={line.number} line={line} reader={lineReader} />);
    return {
      ...(reply?.sealed ? { quoted: byId.get(reply.id) } : {}),
      ...(lines.unencrypted.has(id) ? { unencrypted: true } : {}),
      ...(fromRemoved?.has(id) ? { fromRemoved: true } : {}),
      ...(reasonBelow.has(id) ? { reasonBelow: true } : {}),
      ...(above ? { above: draw(above) } : {}),
      ...(below.length > 0 || (last && tail) ? { below: [...draw(below), last ? tail : null] } : {}),
      ...(lines.readableDays.has(id) ? { dayNote: NOT_ENCRYPTED_DAY } : {}),
    };
  };
  const renderRow = useCallback(
    (message: Message, ctx: MessageRowContext) => (
      <ChatRow
        message={message}
        index={ctx.index}
        grouped={ctx.grouped}
        dayShownAbove={ctx.dayShownAbove}
        showDaySeparator={ctx.showDaySeparator}
        showUnreadDivider={ctx.showUnreadDivider}
        isHighlighted={ctx.isHighlighted}
        seen={message.id === seen?.messageId ? seen : undefined}
        tabStop={ctx.isRovingFocused}
        onRovingKeyDown={ctx.onRovingKeyDown}
        onRovingFocus={ctx.onRovingFocus}
        {...encryptionRow(message.id, message.id === newest)}
      />
    ),
    // `encryptionRow` reads these
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [seen, lines, lineReader, tail, newest, byId, reasonBelow, fromRemoved],
  );
  return (
    <MessageListCore
      ref={conversation.listRef}
      orderedMessages={conversation.orderedMessages}
      renderRow={renderRow}
      renderLoadFailed={renderPageFailed}
      onEscapeToInput={onEscapeToInput}
      {...conversation.list}
    />
  );
}
