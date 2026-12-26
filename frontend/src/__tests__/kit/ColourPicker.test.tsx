import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen } from '@testing-library/react';
import { ColourPicker, KitProvider, PICKER_SETTLE_MS } from '../../kit';

const onPreview = vi.fn();
const onChange = vi.fn();

const show = () =>
  render(
    <KitProvider base="#8e75ff" mode="dark" intensity="minimal">
      <ColourPicker label="Accent picker" value="#112233" onPreview={onPreview} onChange={onChange} />
    </KitProvider>,
  );
const input = () => screen.getByLabelText<HTMLInputElement>('Accent picker');
const drag = (hex: string) => fireEvent.input(input(), { target: { value: hex } });
const wait = (ms: number) => act(() => void vi.advanceTimersByTime(ms));

beforeEach(() => {
  vi.useFakeTimers();
  onPreview.mockReset();
  onChange.mockReset();
});
afterEach(() => vi.useRealTimers());

describe('ColourPicker', () => {
  it('is the browser color input, named, showing the color', () => {
    show();
    expect(input()).toHaveAttribute('type', 'color');
    expect(input()).toHaveValue('#112233');
  });

  it('previews every color of a drag and chooses once, when it rests', () => {
    show();
    for (const hex of ['#200000', '#400000', '#600000']) {
      drag(hex);
      wait(PICKER_SETTLE_MS - 1);
    }
    expect(onPreview.mock.calls).toEqual([['#200000'], ['#400000'], ['#600000']]);
    expect(onChange).not.toHaveBeenCalled();
    expect(input()).toHaveValue('#600000');
    wait(1);
    expect(onChange.mock.calls).toEqual([['#600000']]);
    expect(onPreview).toHaveBeenLastCalledWith(null);
    wait(PICKER_SETTLE_MS * 3);
    expect(onChange).toHaveBeenCalledTimes(1);
  });

  it('chooses at once when it loses focus', () => {
    show();
    drag('#abcdef');
    fireEvent.blur(input());
    expect(onChange.mock.calls).toEqual([['#abcdef']]);
  });

  it('keeps the choice when it goes away mid-drag', () => {
    const view = show();
    drag('#abcdef');
    view.unmount();
    expect(onChange.mock.calls).toEqual([['#abcdef']]);
  });

  it('chooses nothing when the drag ends where it began', () => {
    show();
    drag('#abcdef');
    drag('#112233');
    wait(PICKER_SETTLE_MS);
    expect(onChange).not.toHaveBeenCalled();
    expect(onPreview).toHaveBeenLastCalledWith(null);
  });
});
