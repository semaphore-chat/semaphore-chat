import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from 'vitest';
import { act, fireEvent, screen } from '@testing-library/react';
import { TriState, type TriStateProps, type TriStateValue } from '../../kit';
import { derivePalette } from '../../theme/derive/derivePalette';
import { contrastRatio, parseHex } from '../../theme/derive/oklch';
import { colourParams } from '../../theme/generated/colourParams';
import { renderWithKit } from '../test-utils/renderWithKit';

let consoleError: MockInstance;
beforeEach(() => {
  consoleError = vi.spyOn(console, 'error');
});
afterEach(() => {
  expect(consoleError).not.toHaveBeenCalled();
  consoleError.mockRestore();
});

const WHY = 'You need Send messages to change this.';

function Controlled({
  initial = 'inherit',
  onChange = () => {},
  ...props
}: Partial<TriStateProps> & { initial?: TriStateValue }) {
  const [value, setValue] = useState<TriStateValue>(initial);
  return (
    <TriState
      label="Send messages"
      {...props}
      value={value}
      onChange={(next) => {
        onChange(next);
        setValue(next);
      }}
    />
  );
}

const radio = (name: string) => screen.getByRole('radio', { name });

describe('TriState', () => {
  it('is a radio group named by the label, with a named segment for each value', () => {
    renderWithKit(<Controlled description="Send messages and replies" hint="Inherit: allowed" />);
    const group = screen.getByRole('radiogroup', { name: 'Send messages' });
    expect(group).toHaveAccessibleDescription('Send messages and replies Inherit: allowed');
    expect(screen.getAllByRole('radio').map((node) => node.getAttribute('aria-label'))).toEqual(['Deny', 'Inherit', 'Allow']);
    expect(radio('Inherit')).toBeChecked();
    expect(radio('Inherit')).toHaveAccessibleDescription('Inherit: allowed');
  });

  it('draws an icon in every segment, so the value does not rest on colour', () => {
    renderWithKit(<Controlled />);
    const icons = screen.getAllByRole('radio').map((node) => node.querySelector('svg')?.innerHTML);
    expect(new Set(icons).size).toBe(3);
  });

  it('chooses on press, and not again when it is already chosen', async () => {
    const onChange = vi.fn();
    const { user } = renderWithKit(<Controlled onChange={onChange} />);
    await user.click(radio('Deny'));
    await user.click(radio('Deny'));
    expect(onChange.mock.calls).toEqual([['deny']]);
    expect(radio('Deny')).toBeChecked();
  });

  it('has one tab stop, and the arrows move and select, wrapping', async () => {
    const onChange = vi.fn();
    const { user } = renderWithKit(
      <>
        <button type="button">before</button>
        <Controlled onChange={onChange} />
        <button type="button">after</button>
      </>,
    );
    act(() => screen.getByRole('button', { name: 'before' }).focus());
    await user.tab();
    expect(radio('Inherit')).toHaveFocus();
    await user.keyboard('{ArrowRight}');
    expect(radio('Allow')).toHaveFocus();
    await user.keyboard('{ArrowDown}');
    expect(radio('Deny')).toHaveFocus();
    await user.keyboard('{ArrowLeft}');
    await user.keyboard('{ArrowUp}');
    expect(radio('Inherit')).toHaveFocus();
    expect(onChange.mock.calls.map(([value]) => value)).toEqual(['allow', 'deny', 'allow', 'inherit']);
    await user.tab();
    expect(screen.getByRole('button', { name: 'after' })).toHaveFocus();
  });

  it('a blocked segment takes focus, is described by the reason and cannot be chosen', async () => {
    const onChange = vi.fn();
    const { user } = renderWithKit(<Controlled onChange={onChange} blocked={['allow']} reason={WHY} />);
    expect(radio('Allow')).toHaveAttribute('aria-disabled', 'true');
    expect(radio('Allow')).toHaveAccessibleDescription(WHY);
    expect(radio('Deny')).not.toHaveAttribute('aria-disabled');
    act(() => radio('Inherit').focus());
    await user.keyboard('{ArrowRight}');
    expect(radio('Allow')).toHaveFocus();
    await user.keyboard('{Enter}');
    await user.click(radio('Allow'));
    expect(onChange).not.toHaveBeenCalled();
    expect(radio('Inherit')).toBeChecked();
    // Focus goes on round from the blocked one.
    await user.keyboard('{ArrowRight}');
    expect(onChange.mock.calls).toEqual([['deny']]);
  });

  it('shows the reason on a press of a blocked segment (a touch opens no tooltip) until focus leaves', async () => {
    const { user } = renderWithKit(<Controlled blocked={['deny']} reason={WHY} />);
    const line = screen.getByRole('status');
    const hidden = () => getComputedStyle(line).position === 'absolute';
    expect(hidden()).toBe(true);
    await user.pointer({ keys: '[TouchA]', target: radio('Deny') });
    expect(hidden()).toBe(false);
    expect(line).toHaveTextContent(WHY);
    act(() => (document.activeElement as HTMLElement).blur());
    expect(hidden()).toBe(true);
  });

  it('shows the reason in a tooltip on hover', async () => {
    const { user } = renderWithKit(<Controlled blocked={['deny']} reason={WHY} />);
    await user.hover(radio('Deny'));
    expect(await screen.findByRole('tooltip')).toHaveTextContent(WHY);
  });

  // Arrowing onto a blocked segment is in browser-tests/tri-state.spec.ts: jsdom misjudges `:focus-visible` there.
  it('shows the reason in a tooltip on keyboard focus', async () => {
    const { user } = renderWithKit(<Controlled initial="deny" blocked={['deny']} reason={WHY} />);
    await user.tab();
    expect(radio('Deny')).toHaveFocus();
    expect(await screen.findByRole('tooltip')).toHaveTextContent(WHY);
  });

  it('disabled as a whole takes no press or focus and always says why', async () => {
    const onChange = vi.fn();
    const { user } = renderWithKit(<Controlled initial="allow" disabled reason={WHY} onChange={onChange} />);
    for (const node of screen.getAllByRole('radio')) expect(node).toBeDisabled();
    // The disabled segments take no pointer, which user-event refuses to click through.
    fireEvent.click(radio('Deny'));
    await user.tab();
    expect(onChange).not.toHaveBeenCalled();
    expect(document.body).toHaveFocus();
    expect(getComputedStyle(screen.getByRole('status')).position).not.toBe('absolute');
  });

  it('reads on every palette: each selected segment has at least 4.5:1 between its icon and its fill', () => {
    for (const base of ['#8E75FF', '#0d9488', '#e11d48', '#f59e0b', '#64748b', '#000000', '#ffffff']) {
      for (const mode of ['dark', 'light'] as const) {
        for (const intensity of Object.keys(colourParams.intensity) as (keyof typeof colourParams.intensity)[]) {
          const palette = derivePalette(base, mode, intensity);
          for (const [fill, ink] of [
            [palette.danger, palette.onDanger],
            [palette.textSecondary, palette.ground],
            [palette.positive, palette.ground],
          ]) {
            expect(contrastRatio(parseHex(ink), parseHex(fill)), `${base} ${mode} ${intensity}`).toBeGreaterThanOrEqual(4.5);
          }
        }
      }
    }
  });
});
