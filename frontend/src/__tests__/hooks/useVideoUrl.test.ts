import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderHook } from '@testing-library/react';

// Mock env
vi.mock('../../config/env', () => ({
  getApiUrl: (path: string) => `http://localhost:3000/api${path}`,
}));

import { useVideoUrl } from '../../hooks/useVideoUrl';

describe('useVideoUrl', () => {
  const mockFetch = vi.fn();

  beforeEach(() => {
    vi.clearAllMocks();
    // Stub fetch fresh each test (vi.restoreAllMocks unstubs globals)
    vi.stubGlobal('fetch', mockFetch);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  describe('web platform', () => {
    it('should return a plain URL for web', () => {
      const { result } = renderHook(() => useVideoUrl('file-123'));

      expect(result.current.url).toBe('http://localhost:3000/api/file/file-123');
      expect(result.current.isLoading).toBe(false);
    });

    it('should return null URL when fileId is null', () => {
      const { result } = renderHook(() => useVideoUrl(null));

      expect(result.current.url).toBeNull();
      expect(result.current.isLoading).toBe(false);
    });

    it('should not call fetch on web', () => {
      renderHook(() => useVideoUrl('file-123'));

      expect(mockFetch).not.toHaveBeenCalled();
    });

    it('should provide a no-op refresh function on web', () => {
      const { result } = renderHook(() => useVideoUrl('file-123'));

      expect(() => result.current.refresh()).not.toThrow();
      expect(mockFetch).not.toHaveBeenCalled();
    });

    it('should update URL when fileId changes', () => {
      const { result, rerender } = renderHook(
        ({ fileId }) => useVideoUrl(fileId),
        { initialProps: { fileId: 'file-a' as string | null } },
      );

      expect(result.current.url).toBe('http://localhost:3000/api/file/file-a');

      rerender({ fileId: 'file-b' });
      expect(result.current.url).toBe('http://localhost:3000/api/file/file-b');

      rerender({ fileId: null });
      expect(result.current.url).toBeNull();
    });
  });
});
