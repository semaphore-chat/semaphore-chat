/** The DM call's split ratio, saved under the old DM page's key so both shells agree. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { DM_STAGE_RATIO_KEY, readDmStageRatio, useDmStageRatio } from '../../data/dmStageRatio';

afterEach(() => {
  localStorage.clear();
  vi.restoreAllMocks();
});

describe('dmStageRatio', () => {
  it('uses the old DM page key', () => {
    expect(DM_STAGE_RATIO_KEY).toBe('semaphore_dm_stage_ratio');
  });

  it('reads a saved ratio; nothing or nonsense saved is undefined (the pane default)', () => {
    expect(readDmStageRatio()).toBeUndefined();
    localStorage.setItem(DM_STAGE_RATIO_KEY, '0.3');
    expect(readDmStageRatio()).toBe(0.3);
    localStorage.setItem(DM_STAGE_RATIO_KEY, '"wide"');
    expect(readDmStageRatio()).toBeUndefined();
    localStorage.setItem(DM_STAGE_RATIO_KEY, '7');
    expect(readDmStageRatio()).toBeUndefined();
    localStorage.setItem(DM_STAGE_RATIO_KEY, '{not json');
    expect(readDmStageRatio()).toBeUndefined();
  });

  it('a commit updates the ratio and saves it', () => {
    const { result } = renderHook(() => useDmStageRatio());
    expect(result.current[0]).toBeUndefined();
    act(() => result.current[1](0.65));
    expect(result.current[0]).toBe(0.65);
    expect(localStorage.getItem(DM_STAGE_RATIO_KEY)).toBe('0.65');
  });

  it('storage that throws reads as nothing saved and a commit still updates the ratio', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    const { result } = renderHook(() => useDmStageRatio());
    expect(result.current[0]).toBeUndefined();
    act(() => result.current[1](0.4));
    expect(result.current[0]).toBe(0.4);
  });
});
