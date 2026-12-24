/**
 * Every place that draws a message's words as a one-line preview drops bidi embeddings, overrides and isolates
 * (the plain marks stay). One assertion per call site.
 */
import { describe, expect, it, vi } from 'vitest';
import { screen } from '@testing-library/react';
import { createMessage, createSpan } from '../test-utils';
import { renderWithKit } from '../test-utils/renderWithKit';
import { MessageQuote } from '../../kit';
import { segmentsLine } from '../../data/chat/toSegments';
import { replyBannerLine, toQuoteView } from '../../data/chat/messageRowModel';
import { getMessageActionModel, messageCopyText } from '../../data/chat/messageActionModel';
import { pinnedText } from '../../data/chat/usePinnedList';
import { resultText } from '../../shell/lounge/screens/chat/SearchPanel';
import { buildPreviewText } from '../../hooks/useMessageListAnnouncer';
import { plainSpanText } from '../../utils/notificationHelpers';
import { spansToText } from '../../utils/mentionParser';
import { SpanType } from '../../types/message.type';

const BIDI = /[‪-‮⁦-⁩]/;
const dirty = 'ab‮cd⁦ e‏';
const clean = 'abcd e‏';
const spans = [{ type: SpanType.PLAINTEXT, text: dirty }] as never;

describe('previews drop bidi controls', () => {
  it('segmentsLine', () => {
    expect(segmentsLine([{ type: 'text', text: dirty }])).toBe(clean);
  });
  it('toQuoteView', () => {
    const view = toQuoteView({ id: 'm', authorId: 'a', spans, deletedAt: null } as never);
    expect(view?.line).toBe(clean);
  });
  it('pinnedText', () => {
    expect(pinnedText({ spans } as never)).toBe(clean);
  });
  it('a search result', () => {
    expect(resultText({ spans } as never)).toBe(clean);
  });
  it('the announcer line', () => {
    const text = buildPreviewText(
      createMessage({ spans: [createSpan({ text: dirty }), { type: SpanType.SPECIAL_MENTION, specialKind: 'he‮re' } as never] }),
    );
    expect(text).not.toMatch(BIDI);
    expect(text).toContain(clean);
  });
  it('plainSpanText (desktop notification body)', () => {
    expect(plainSpanText(spans)).toBe(clean);
  });
  it('the lounge reply banner line', () => {
    expect(replyBannerLine(spans)).toBe(clean);
  });
  it('the copy text (helper and the model\'s Copy action)', async () => {
    expect(messageCopyText(spans)).toBe(clean);
    const write = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText: write }, configurable: true });
    const noop = () => undefined;
    const copy = getMessageActionModel({
      message: createMessage({ spans }),
      canEdit: false,
      canDelete: false,
      canPin: false,
      canReact: false,
      canThread: false,
      isPinned: false,
      handlers: { onEdit: noop, onDelete: noop, onPin: noop, onUnpin: noop, onReplyInThread: noop, onAddReaction: noop },
    }).find((action) => action.key === 'copy');
    await copy?.run();
    expect(write).toHaveBeenCalledWith(clean);
  });
  it('spansToText keeps the stored text, so editing a message does not rewrite it', () => {
    expect(spansToText(spans)).toBe(dirty);
  });
  it('MessageQuote line and label', () => {
    const { container } = renderWithKit(<MessageQuote author="aiko" line={dirty} onOpen={() => {}} />);
    expect(container.textContent).not.toMatch(BIDI);
    expect(screen.getByRole('button').getAttribute('aria-label')).toBe(`Reply to aiko: ${clean}`);
  });
});
