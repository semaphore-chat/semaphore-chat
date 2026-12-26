import { describe, expect, it } from 'vitest';
import { handleAt, moveHandle, nearestHandle, rulerMarks } from '../../kit/controls/trimMath';

const values = { max: 120, start: 60, end: 120 };

describe('trim math (as the desktop client has it)', () => {
  it('keeps a handle inside the buffer and a second from the other', () => {
    expect(moveHandle(values, 'start', -5)).toBe(0);
    expect(moveHandle(values, 'start', 500)).toBe(119);
    expect(moveHandle(values, 'end', 0)).toBe(61);
    expect(moveHandle(values, 'end', 500)).toBe(120);
  });

  it('grabs the nearer handle within reach', () => {
    expect(handleAt(values, 65, 120, 10)).toBe('start');
    expect(handleAt(values, 115, 120, 10)).toBe('end');
    expect(handleAt(values, 90, 120, 10)).toBeNull();
    expect(handleAt(values, 0, 0, 10)).toBeNull();
    // On top of each other: left of them takes the start
    expect(handleAt({ max: 100, start: 50, end: 50 }, 49, 100, 10)).toBe('start');
    expect(handleAt({ max: 100, start: 50, end: 50 }, 51, 100, 10)).toBe('end');
  });

  it('gives a press to the start left of the range, the end right of it, the nearer inside', () => {
    const range = { max: 100, start: 20, end: 60 };
    expect(nearestHandle(range, 5)).toBe('start');
    expect(nearestHandle(range, 90)).toBe('end');
    expect(nearestHandle(range, 40)).toBe('start');
    expect(nearestHandle(range, 41)).toBe('end');
  });

  it('spaces the ruler by the buffer and the room there is', () => {
    expect(rulerMarks(120, 13)).toEqual([0, 30, 60, 90, 120]);
    expect(rulerMarks(600, 13)).toEqual(Array.from({ length: 11 }, (_, i) => i * 60));
    expect(rulerMarks(600, 5)).toEqual([0, 300, 600]);
    expect(rulerMarks(20, 13)).toEqual([0]);
  });
});
