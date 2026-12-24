import { describe, it, expect, vi } from 'vitest';
import { renderHook } from '@testing-library/react';

// Mock env
vi.mock('../../config/env', () => ({
  getApiUrl: (path: string) => `http://localhost:3000/api${path}`,
}));

import { useVideoUrl } from '../../hooks/useVideoUrl';

describe('useVideoUrl', () => {
  it('returns a plain URL', () => {
    const { result } = renderHook(() => useVideoUrl('file-123'));

    expect(result.current).toBe('http://localhost:3000/api/file/file-123');
  });

  it('returns null when fileId is null', () => {
    const { result } = renderHook(() => useVideoUrl(null));

    expect(result.current).toBeNull();
  });

  it('updates the URL when fileId changes', () => {
    const { result, rerender } = renderHook(
      ({ fileId }) => useVideoUrl(fileId),
      { initialProps: { fileId: 'file-a' as string | null } },
    );

    expect(result.current).toBe('http://localhost:3000/api/file/file-a');

    rerender({ fileId: 'file-b' });
    expect(result.current).toBe('http://localhost:3000/api/file/file-b');

    rerender({ fileId: null });
    expect(result.current).toBeNull();
  });
});
