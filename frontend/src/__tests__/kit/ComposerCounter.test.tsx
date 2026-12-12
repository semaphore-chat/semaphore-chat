import { describe, expect, it, vi } from 'vitest';
import { screen } from '@testing-library/react';
import { Composer, counterSpoken, type ComposerProps } from '../../kit';
import { renderWithKit } from '../test-utils/renderWithKit';
import { expectNoAxeViolations, runAxe } from '../test-utils/a11y';

const counter = () => document.querySelector('[data-kit-composer-counter]');

function draw(props: Partial<ComposerProps> = {}) {
  return renderWithKit(<Composer label="Message #general" value="words" onChange={vi.fn()} onSubmit={vi.fn()} {...props} />);
}

describe('Composer counter', () => {
  it('says what is left or over, as the native clients', () => {
    expect(counterSpoken(212)).toBe('212 characters left');
    expect(counterSpoken(1)).toBe('1 character left');
    expect(counterSpoken(0)).toBe('0 characters left');
    expect(counterSpoken(-1)).toBe('1 character over the limit');
    expect(counterSpoken(-1204)).toBe('1204 characters over the limit');
  });

  it('is not there without a count', () => {
    draw();
    expect(counter()).toBeNull();
  });

  it('shows the characters left beside Send, with its words for a screen reader', () => {
    draw({ counter: 212 });
    expect(counter()).toHaveTextContent('212');
    expect(screen.getByText('212 characters left')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Send message' })).not.toHaveAttribute('aria-disabled', 'true');
  });

  it('over the limit: the negative count, and Send off (Enter and the button do nothing)', async () => {
    const onSubmit = vi.fn();
    const { user } = draw({ counter: -27, canSend: false, onSubmit });
    expect(counter()).toHaveTextContent('-27');
    expect(screen.getByText('27 characters over the limit')).toBeInTheDocument();
    const send = screen.getByRole('button', { name: 'Send message' });
    expect(send).toHaveAttribute('aria-disabled', 'true');
    await user.click(send);
    await user.type(screen.getByRole('textbox'), '{Enter}');
    expect(onSubmit).not.toHaveBeenCalled();
  });

  it('inline in save mode sits at the end of the hint, and save does nothing over the limit', async () => {
    const onSubmit = vi.fn();
    const { user } = draw({ mode: 'save', inline: true, onCancel: vi.fn(), counter: -3, canSend: false, onSubmit });
    expect(counter()?.parentElement).toContainElement(screen.getByRole('button', { name: 'Save changes' }));
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    expect(onSubmit).not.toHaveBeenCalled();
  });

  it('has no accessibility violations near and over the limit', async () => {
    const { container, unmount } = draw({ counter: 12 });
    expectNoAxeViolations(await runAxe(container));
    unmount();
    const over = draw({ counter: -5, canSend: false });
    expectNoAxeViolations(await runAxe(over.container));
  });
});
