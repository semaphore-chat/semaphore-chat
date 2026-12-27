import { describe, it, expect, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';

vi.mock('../../../shell/lounge/pieces/community/EntranceSoundDialog', () => ({ EntranceSoundDialog: () => null }));

import { useEntranceSoundDialog } from '../../../shell/lounge/pieces/community/useEntranceSoundDialog';

const view = () =>
  renderHook(({ id }: { id: string | null }) => useEntranceSoundDialog(id), { initialProps: { id: 'a' as string | null } });
const isOpen = (element: ReturnType<typeof useEntranceSoundDialog>['element']) =>
  element !== null && (element.props as { open: boolean }).open;

describe('useEntranceSoundDialog', () => {
  it('stays closed after you leave its community and come back', () => {
    const { result, rerender } = view();
    act(() => result.current.open());
    expect(isOpen(result.current.element)).toBe(true);
    rerender({ id: 'b' });
    rerender({ id: 'a' });
    expect(result.current.element).toBeNull();
  });

  it('is only hidden while there is no community (a call between rooms)', () => {
    const { result, rerender } = view();
    act(() => result.current.open());
    rerender({ id: null });
    expect(result.current.element).toBeNull();
    rerender({ id: 'a' });
    expect(isOpen(result.current.element)).toBe(true);
  });
});
