import { describe, it, expect, beforeEach } from 'vitest';
import { renderHook, act } from '@testing-library/react';
import { useReplyAndEdit, type UseReplyAndEditOptions } from '../../../data/chat/useReplyAndEdit';
import { createMessage, resetFactoryCounter } from '../../test-utils/factories';
import { VoiceSessionType } from '../../../contexts/VoiceContext';

describe('useReplyAndEdit', () => {
  beforeEach(() => resetFactoryCounter());

  const channel = (contextId: string): UseReplyAndEditOptions => ({ contextType: VoiceSessionType.Channel, contextId });
  const setup = () => renderHook(useReplyAndEdit, { initialProps: channel('channel-1') });

  it('holds the message being replied to', () => {
    const target = createMessage({ id: 'm-1' });
    const { result } = setup();

    act(() => result.current.handleQuoteReply(target));
    expect(result.current.replyToMessage).toBe(target);
  });

  it('cancels a reply', () => {
    const { result } = setup();
    act(() => result.current.handleQuoteReply(createMessage({ id: 'm-1' })));
    act(() => result.current.handleCancelReply());
    expect(result.current.replyToMessage).toBeNull();
  });

  it('drops the reply when the conversation changes', () => {
    const { result, rerender } = setup();
    act(() => result.current.handleQuoteReply(createMessage({ id: 'm-1' })));

    rerender(channel('channel-2'));
    expect(result.current.replyToMessage).toBeNull();
  });
});
