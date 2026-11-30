import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from 'vitest';
import { screen } from '@testing-library/react';
import { LevelMeter } from '../../kit';
import { renderWithKit } from '../test-utils/renderWithKit';
import { expectNoAxeViolations, runAxe } from '../test-utils/a11y';

let consoleError: MockInstance;
beforeEach(() => {
  consoleError = vi.spyOn(console, 'error');
});
afterEach(() => {
  expect(consoleError).not.toHaveBeenCalled();
  consoleError.mockRestore();
});

describe('LevelMeter', () => {
  it('is a meter named by its label, from 0 to 100', () => {
    renderWithKit(<LevelMeter label="Microphone level" value={40} />);
    const meter = screen.getByRole('meter', { name: 'Microphone level' });
    expect(meter).toHaveAttribute('aria-valuenow', '40');
    expect(meter).toHaveAttribute('aria-valuemin', '0');
    expect(meter).toHaveAttribute('aria-valuemax', '100');
  });

  it.each([
    [-5, '0'],
    [250, '100'],
    [Number.NaN, '0'],
    [42.6, '43'],
    [0, '0'],
    [100, '100'],
  ])('clamps and rounds %s to %s', (value, expected) => {
    renderWithKit(<LevelMeter label="Microphone level" value={value} />);
    expect(screen.getByRole('meter')).toHaveAttribute('aria-valuenow', expected);
  });

  it.each([
    [0, '0%'],
    [40, '40%'],
    [100, '100%'],
  ])('fills to %s (%s)', (value, width) => {
    const { container } = renderWithKit(<LevelMeter label="Microphone level" value={value} />);
    expect(container.querySelector('[data-kit-level-fill]')).toHaveStyle({ width });
  });

  it('marks the threshold across the track when one is given', () => {
    const { container } = renderWithKit(<LevelMeter label="Microphone level" value={40} threshold={80} />);
    const marker = container.querySelector('[data-kit-level-threshold]');
    expect(marker).not.toBeNull();
    expect(marker).toHaveStyle({ left: '80%' });
    expect(marker).toHaveAttribute('aria-hidden', 'true');
  });

  it('has no marker without a threshold, or one that is not a number', () => {
    const { container, unmount } = renderWithKit(<LevelMeter label="Microphone level" value={40} />);
    expect(container.querySelector('[data-kit-level-threshold]')).toBeNull();
    unmount();
    const nan = renderWithKit(<LevelMeter label="Microphone level" value={40} threshold={Number.NaN} />);
    expect(nan.container.querySelector('[data-kit-level-threshold]')).toBeNull();
  });

  it.each([
    [-20, '0%'],
    [150, '100%'],
  ])('keeps a threshold of %s on the track (%s)', (threshold, left) => {
    const { container } = renderWithKit(<LevelMeter label="Microphone level" value={40} threshold={threshold} />);
    expect(container.querySelector('[data-kit-level-threshold]')).toHaveStyle({ left });
  });

  it('has no axe violations', async () => {
    const { container } = renderWithKit(<LevelMeter label="Microphone level" value={70} threshold={90} />);
    expectNoAxeViolations(await runAxe(container));
  });
});
