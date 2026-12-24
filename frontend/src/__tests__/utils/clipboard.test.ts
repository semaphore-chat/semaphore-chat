import { describe, it, expect, vi, beforeEach } from 'vitest';
import { copyToClipboard } from '../../utils/clipboard';

describe('copyToClipboard', () => {
  const writeText = vi.fn();

  beforeEach(() => {
    writeText.mockReset().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
  });

  it('writes through the Web Clipboard API', async () => {
    await copyToClipboard('hello');
    expect(writeText).toHaveBeenCalledWith('hello');
  });

  it('passes a refusal on to the caller', async () => {
    writeText.mockRejectedValue(new Error('denied'));
    await expect(copyToClipboard('hello')).rejects.toThrow('denied');
  });
});
