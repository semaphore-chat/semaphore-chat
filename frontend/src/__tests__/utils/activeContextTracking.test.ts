import {
  isOnScreen,
  isViewedAndFocused,
  NOTHING_VIEWED,
  setShownThread,
  setViewedConversation,
} from '../../utils/activeContextTracking';

const channel = { ...NOTHING_VIEWED, channelId: 'ch-1' };

describe('activeContextTracking', () => {
  let hasFocusSpy: ReturnType<typeof vi.spyOn>;

  const visibility = (value: DocumentVisibilityState) =>
    Object.defineProperty(document, 'visibilityState', { value, configurable: true });

  beforeEach(() => {
    hasFocusSpy = vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    visibility('visible');
  });

  afterEach(() => {
    hasFocusSpy.mockRestore();
    setViewedConversation(NOTHING_VIEWED);
  });

  it('is viewed when shown and focused', () => {
    setViewedConversation(channel);
    expect(isViewedAndFocused({ channelId: 'ch-1' })).toBe(true);
    expect(isViewedAndFocused({ channelId: 'ch-10' })).toBe(false);
    expect(isViewedAndFocused({})).toBe(false);
    expect(isViewedAndFocused({ channelId: null, directMessageGroupId: null })).toBe(false);
  });

  it('is not viewed in a blurred or hidden window, though still on screen', () => {
    setViewedConversation(channel);
    hasFocusSpy.mockReturnValue(false);
    expect(isViewedAndFocused({ channelId: 'ch-1' })).toBe(false);
    hasFocusSpy.mockReturnValue(true);
    visibility('hidden');
    expect(isViewedAndFocused({ channelId: 'ch-1' })).toBe(false);
    expect(isOnScreen({ channelId: 'ch-1' })).toBe(true);
  });

  it('matches a DM group', () => {
    setViewedConversation({ ...NOTHING_VIEWED, directMessageGroupId: 'dm-1' });
    expect(isViewedAndFocused({ directMessageGroupId: 'dm-1' })).toBe(true);
    expect(isViewedAndFocused({ directMessageGroupId: 'dm-2' })).toBe(false);
  });

  it('shows a thread reply only when its thread is open', () => {
    setViewedConversation(channel);
    expect(isOnScreen({ channelId: 'ch-1', parentMessageId: 'p-1' })).toBe(false);
    setViewedConversation({ ...channel, threadId: 'p-1' });
    expect(isOnScreen({ channelId: 'ch-1', parentMessageId: 'p-1' })).toBe(true);
    expect(isOnScreen({ channelId: 'ch-1', parentMessageId: 'p-2' })).toBe(false);
    expect(isOnScreen({ channelId: 'ch-1' })).toBe(true);
  });

  it('takes the thread a screen reports for its channel over the router’s', () => {
    setViewedConversation({ ...channel, threadId: 'p-1', threadCovers: true });
    setShownThread({ channelId: 'ch-1', threadId: 'p-2', threadCovers: false });
    expect(isOnScreen({ channelId: 'ch-1', parentMessageId: 'p-2' })).toBe(true);
    expect(isOnScreen({ channelId: 'ch-1' })).toBe(true);
    setShownThread({ channelId: 'ch-2', threadId: 'p-3', threadCovers: false });
    expect(isOnScreen({ channelId: 'ch-1', parentMessageId: 'p-1' })).toBe(true);
    setShownThread(null);
  });

  it('under a covering thread shows only that thread', () => {
    setViewedConversation({ ...channel, threadId: 'p-1', threadCovers: true });
    expect(isOnScreen({ channelId: 'ch-1' })).toBe(false);
    expect(isOnScreen({ channelId: 'ch-1', parentMessageId: 'p-1' })).toBe(true);
    expect(isOnScreen({ channelId: 'ch-1', parentMessageId: 'p-2' })).toBe(false);
  });
});
