import { describe, expect, it, vi } from 'vitest';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { Button, confirmsPhrase, useConfirmDestructive } from '../../kit';
import { renderWithKit } from '../test-utils/renderWithKit';

describe('confirmsPhrase', () => {
  it.each([
    ['Lumen Studio', 'Lumen Studio', true],
    ['  Lumen Studio ', 'Lumen Studio', true],
    ['Lumen Studio', ' Lumen Studio  ', true],
    ['lumen studio', 'Lumen Studio', false],
    ['Lumen  Studio', 'Lumen Studio', false],
    ['Lumen', 'Lumen Studio', false],
    ['Cafe', 'Café', false],
    // Not normalised, as desktop's and Android's rule: the same code points.
    ['Cafe\u0301', 'Café', false],
    ['', '', false],
    ['   ', '  ', false],
    // One set of edge spaces in every client: Unicode White_Space and U+FEFF.
    ['\uFEFFLumen', 'Lumen', true],
    ['Lumen', '\uFEFFLumen', true],
    ['\u0085Lumen\u0085', 'Lumen', true],
    ['\u00A0Lumen\u3000', 'Lumen', true],
    ['\u001CLumen', 'Lumen', false],
    ['Lumen\u200B', 'Lumen', false],
    ['\uFEFF', '\uFEFF', false],
  ])('%j against %j is %s', (typed, phrase, expected) => {
    expect(confirmsPhrase(typed, phrase)).toBe(expected);
  });
});

function Harness({ run, name = 'Lumen Studio' }: { run: () => Promise<void>; name?: string }) {
  const remove = useConfirmDestructive({
    title: 'Delete Lumen Studio?',
    description: 'It goes for everyone.',
    confirmLabel: 'Delete community',
    phrase: { phrase: name, label: 'Community name' },
    run,
  });
  return (
    <>
      <Button onClick={remove.request}>Open</Button>
      {remove.dialog}
    </>
  );
}

const open = async (user: ReturnType<typeof renderWithKit>['user']) => {
  await user.click(screen.getByRole('button', { name: 'Open' }));
  const field = await screen.findByRole('textbox', { name: 'Community name' });
  await waitFor(() => expect(field).toHaveFocus());
  return field;
};

describe('a typed confirmation', () => {
  it('starts in the field, which says what to type, and confirms only once it matches', async () => {
    const run = vi.fn(() => Promise.resolve());
    const { user } = renderWithKit(<Harness run={run} />);
    const field = await open(user);
    expect(field).toHaveAccessibleDescription('Type \u201cLumen Studio\u201d to confirm.');
    const confirm = screen.getByRole('button', { name: 'Delete community' });
    await user.type(field, 'Lumen{Enter}');
    expect(confirm).toBeDisabled();
    expect(run).not.toHaveBeenCalled();
    await user.type(field, ' Studio');
    expect(confirm).toBeEnabled();
    await user.keyboard('{Enter}');
    expect(run).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('locks the field while working and keeps the focus in the dialog; a failure keeps the text; Escape cancels', async () => {
    let fail: (error: unknown) => void = () => {};
    const run = vi.fn(
      () =>
        new Promise<void>((_, reject) => {
          fail = reject;
        }),
    );
    const { user } = renderWithKit(<Harness run={run} />);
    const field = await open(user);
    await user.type(field, 'Lumen Studio{Enter}');
    const confirm = screen.getByRole('button', { name: 'Delete community' });
    expect(field).toBeDisabled();
    expect(confirm).toHaveFocus();
    expect(confirm).toHaveAttribute('aria-busy', 'true');
    await user.keyboard('{Enter}{Escape}');
    expect(run).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    fail(new Error('503'));
    await screen.findByText("Couldn't finish that. Try again.");
    expect(field).toBeEnabled();
    expect(field).toHaveValue('Lumen Studio');
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(await open(user)).toHaveValue('');
  });

  it('ignores the Enter that accepts an IME candidate', async () => {
    const run = vi.fn(() => Promise.resolve());
    const { user } = renderWithKit(<Harness run={run} />);
    const field = await open(user);
    await user.type(field, 'Lumen Studio');
    fireEvent.keyDown(field, { key: 'Enter', isComposing: true });
    // Safari sends it after `compositionend`: not composing, keyCode 229.
    fireEvent.keyDown(field, { key: 'Enter', keyCode: 229 });
    expect(run).not.toHaveBeenCalled();
    fireEvent.keyDown(field, { key: 'Enter', keyCode: 13 });
    expect(run).toHaveBeenCalledTimes(1);
  });

  it('shows the spaces in the name as they are, so what is shown is what to type', async () => {
    const { user } = renderWithKit(<Harness name="Lumen  Studio" run={() => Promise.resolve()} />);
    const field = await open(user);
    const line = screen.getByText(/to confirm\.$/);
    expect(line.textContent).toBe('Type \u201cLumen  Studio\u201d to confirm.');
    expect(line).toHaveStyle({ whiteSpace: 'pre-wrap' });
    await user.type(field, 'Lumen  Studio');
    expect(screen.getByRole('button', { name: 'Delete community' })).toBeEnabled();
  });

  it('moves focus to the field when a failure finds the name changed', async () => {
    let fail: (error: unknown) => void = () => {};
    const run = () =>
      new Promise<void>((_, reject) => {
        fail = reject;
      });
    const { user, rerender } = renderWithKit(<Harness run={run} />);
    const field = await open(user);
    await user.type(field, 'Lumen Studio{Enter}');
    rerender(<Harness name="Lumen Rooms" run={run} />);
    fail(new Error('503'));
    await screen.findByText("Couldn't finish that. Try again.");
    expect(screen.getByRole('button', { name: 'Delete community' })).toBeDisabled();
    await waitFor(() => expect(field).toHaveFocus());
  });
});
