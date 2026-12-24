import { describe, it, expect, afterEach } from 'vitest';

import { getInstanceUrl } from '../../config/env';

describe('getInstanceUrl', () => {
  const originalLocation = window.location;

  afterEach(() => {
    // Restore original location
    Object.defineProperty(window, 'location', {
      value: originalLocation,
      writable: true,
      configurable: true,
    });
  });

  it('returns window.location.origin in web browser', () => {
    Object.defineProperty(window, 'location', {
      value: { origin: 'https://semaphore.example.com' },
      writable: true,
      configurable: true,
    });

    expect(getInstanceUrl()).toBe('https://semaphore.example.com');
  });
});
