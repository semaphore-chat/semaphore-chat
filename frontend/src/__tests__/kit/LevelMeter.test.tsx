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
    const marker = container.querySelector<HTMLElement>('[data-kit-level-threshold]');
    expect(marker).not.toBeNull();
    // Centred on 80%, its 2 px held inside the track. (jsdom drops the nested calc() in clamp.)
    expect(marker?.style.left).toBe('clamp(0px, 80% - 1px, 100% - 2px)');
    expect(marker).toHaveAttribute('aria-hidden', 'true');
  });

  it('speaks the level and the threshold', () => {
    renderWithKit(<LevelMeter label="Microphone level" value={40} threshold={80} />);
    expect(screen.getByRole('meter')).toHaveAttribute('aria-valuetext', '40, threshold 80');
  });

  it('names the threshold by thresholdLabel', () => {
    renderWithKit(<LevelMeter label="Microphone level" value={40} threshold={80} thresholdLabel="limit" />);
    expect(screen.getByRole('meter')).toHaveAttribute('aria-valuetext', '40, limit 80');
  });

  it('has no value text without a threshold', () => {
    renderWithKit(<LevelMeter label="Microphone level" value={40} />);
    expect(screen.getByRole('meter')).not.toHaveAttribute('aria-valuetext');
  });

  it('has no marker without a threshold, or one that is not a number', () => {
    const { container, unmount } = renderWithKit(<LevelMeter label="Microphone level" value={40} />);
    expect(container.querySelector('[data-kit-level-threshold]')).toBeNull();
    unmount();
    const nan = renderWithKit(<LevelMeter label="Microphone level" value={40} threshold={Number.NaN} />);
    expect(nan.container.querySelector('[data-kit-level-threshold]')).toBeNull();
  });

  it.each([
    [-20, 'clamp(0px, 0% - 1px, 100% - 2px)'],
    [150, 'clamp(0px, 100% - 1px, 100% - 2px)'],
  ])('keeps a threshold of %s on the track, its whole width inside (%s)', (threshold, left) => {
    const { container } = renderWithKit(<LevelMeter label="Microphone level" value={40} threshold={threshold} />);
    expect(container.querySelector<HTMLElement>('[data-kit-level-threshold]')?.style.left).toBe(left);
  });

  it('has no axe violations', async () => {
    const { container } = renderWithKit(<LevelMeter label="Microphone level" value={70} threshold={90} />);
    expectNoAxeViolations(await runAxe(container));
  });
});
