import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from 'vitest';
import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ColourField, parseHex } from '../../kit';
import { renderWithKit } from '../test-utils/renderWithKit';

let consoleError: MockInstance;
beforeEach(() => {
  consoleError = vi.spyOn(console, 'error');
});
afterEach(() => {
  expect(consoleError).not.toHaveBeenCalled();
  consoleError.mockRestore();
});

const SWATCHES = [
  { value: '#0d9488', label: 'Teal' },
  { value: '#3B82F6', label: 'Blue' },
  { value: '#f43f5e', label: 'Rose' },
];

function Controlled({ onChange = () => {}, initial = '#0d9488', disabled }: { onChange?: (hex: string) => void; initial?: string; disabled?: boolean }) {
  const [value, setValue] = useState(initial);
  return (
    <ColourField
      label="Colour"
      value={value}
      swatches={SWATCHES}
      disabled={disabled}
      onChange={(next) => {
        onChange(next);
        setValue(next);
      }}
    />
  );
}

describe('parseHex', () => {
  it('takes #rgb and #rrggbb, with or without #, in any case', () => {
    expect(parseHex('#ABC')).toBe('#aabbcc');
    expect(parseHex('abcdef')).toBe('#abcdef');
    expect(parseHex('  #8E75FF ')).toBe('#8e75ff');
  });
  it('refuses anything else', () => {
    for (const text of ['', '#', '#12', '#1234', '#12345g', 'red', '#1234567']) expect(parseHex(text), text).toBeNull();
  });
});

describe('ColourField', () => {
  it('is a named group with a radio per swatch; the value is the checked one and the hex field', () => {
    renderWithKit(<Controlled />);
    expect(screen.getByRole('group', { name: 'Colour' })).toBeInTheDocument();
    expect(screen.getAllByRole('radio')).toHaveLength(3);
    expect(screen.getByRole('radio', { name: 'Teal' })).toBeChecked();
    expect(screen.getByRole('textbox', { name: 'Colour (hex)' })).toHaveValue('#0d9488');
  });

  it('a swatch picks its colour, lower-cased, and the field follows', async () => {
    const onChange = vi.fn();
    const user = userEvent.setup();
    renderWithKit(<Controlled onChange={onChange} />);
    await user.click(screen.getByRole('radio', { name: 'Blue' }));
    expect(onChange).toHaveBeenLastCalledWith('#3b82f6');
    expect(screen.getByRole('radio', { name: 'Blue' })).toBeChecked();
    expect(screen.getByRole('textbox', { name: 'Colour (hex)' })).toHaveValue('#3b82f6');
  });

  it('arrows move between swatches', async () => {
    const onChange = vi.fn();
    const user = userEvent.setup();
    renderWithKit(<Controlled onChange={onChange} />);
    await user.click(screen.getByRole('radio', { name: 'Teal' }));
    await user.keyboard('{ArrowRight}');
    expect(onChange).toHaveBeenLastCalledWith('#3b82f6');
  });

  it('a typed colour counts once valid; until then the field says what it wants', async () => {
    const onChange = vi.fn();
    const user = userEvent.setup();
    renderWithKit(<Controlled onChange={onChange} />);
    const field = screen.getByRole('textbox', { name: 'Colour (hex)' });
    await user.clear(field);
    await user.type(field, '#12');
    expect(onChange).not.toHaveBeenCalled();
    expect(field).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByText('Enter a colour like #8e75ff.')).toBeInTheDocument();
    await user.type(field, '3');
    // #123 is a colour (#112233) but may be on its way to six digits: not yet.
    expect(onChange).not.toHaveBeenCalled();
    await user.type(field, '456');
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenLastCalledWith('#123456');
    expect(field).toHaveValue('#123456');
    expect(screen.queryByText('Enter a colour like #8e75ff.')).toBeNull();
    // No swatch is that colour.
    for (const radio of screen.getAllByRole('radio')) expect(radio).not.toBeChecked();
  });

  it('typing six digits calls onChange once; the shorthand waits for blur or Enter', async () => {
    const onChange = vi.fn();
    const user = userEvent.setup();
    renderWithKit(<Controlled onChange={onChange} />);
    const field = screen.getByRole('textbox', { name: 'Colour (hex)' });
    await user.clear(field);
    await user.type(field, '#abcdef');
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenCalledWith('#abcdef');
    onChange.mockClear();
    await user.clear(field);
    await user.type(field, '#abc');
    expect(onChange).not.toHaveBeenCalled();
    await user.tab();
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenCalledWith('#aabbcc');
    onChange.mockClear();
    await user.clear(field);
    await user.type(field, '#123{Enter}');
    expect(onChange).toHaveBeenCalledWith('#112233');
  });

  it('blurring an invalid or unchanged text calls nothing', async () => {
    const onChange = vi.fn();
    const user = userEvent.setup();
    renderWithKit(<Controlled onChange={onChange} />);
    const field = screen.getByRole('textbox', { name: 'Colour (hex)' });
    await user.type(field, '{Backspace}');
    await user.tab();
    expect(onChange).not.toHaveBeenCalled();
    await user.click(field);
    await user.tab();
    expect(onChange).not.toHaveBeenCalled();
  });

  it('without "no colour", emptying the field puts the colour back on blur', async () => {
    const onChange = vi.fn();
    const user = userEvent.setup();
    renderWithKit(<Controlled onChange={onChange} />);
    const field = screen.getByRole('textbox', { name: 'Colour (hex)' });
    await user.clear(field);
    await user.tab();
    expect(field).toHaveValue('#0d9488');
    expect(onChange).not.toHaveBeenCalled();
  });

  it('an empty field is not an error', async () => {
    const user = userEvent.setup();
    renderWithKit(<Controlled />);
    await user.clear(screen.getByRole('textbox', { name: 'Colour (hex)' }));
    expect(screen.getByRole('textbox', { name: 'Colour (hex)' })).not.toHaveAttribute('aria-invalid', 'true');
  });

  it('disabled: no swatch or field can change it', () => {
    renderWithKit(<Controlled disabled />);
    for (const radio of screen.getAllByRole('radio')) expect(radio).toBeDisabled();
    expect(screen.getByRole('textbox', { name: 'Colour (hex)' })).toBeDisabled();
  });
});

describe('ColourField with a no-colour choice', () => {
  function WithNone({ onChange, onInvalidChange }: { onChange(next: string | null): void; onInvalidChange?(invalid: boolean): void }) {
    const [value, setValue] = useState<string | null>(null);
    return (
      <ColourField
        label="Colour"
        noneLabel="No colour"
        swatches={SWATCHES}
        value={value}
        onInvalidChange={onInvalidChange}
        onChange={(next) => {
          onChange(next);
          setValue(next);
        }}
      />
    );
  }

  it('is one more radio, reached with the arrows; choosing it gives null and empties the field', async () => {
    const onChange = vi.fn();
    const user = userEvent.setup();
    renderWithKit(<WithNone onChange={onChange} />);
    const none = screen.getByRole('radio', { name: 'No colour' });
    expect(none).toBeChecked();
    expect(screen.getByRole('textbox', { name: 'Colour (hex)' })).toHaveValue('');
    await user.click(screen.getByRole('radio', { name: 'Rose' }));
    await user.keyboard('{ArrowRight}');
    expect(onChange).toHaveBeenLastCalledWith(null);
    expect(none).toBeChecked();
    expect(screen.getByRole('textbox', { name: 'Colour (hex)' })).toHaveValue('');
  });

  it.each([['blur'], ['Enter']])('emptying the field is "no colour" on %s', async (how) => {
    const onChange = vi.fn();
    const user = userEvent.setup();
    renderWithKit(<WithNone onChange={onChange} />);
    await user.click(screen.getByRole('radio', { name: 'Rose' }));
    await user.clear(screen.getByRole('textbox', { name: 'Colour (hex)' }));
    if (how === 'blur') await user.tab();
    else await user.keyboard('{Enter}');
    expect(onChange).toHaveBeenLastCalledWith(null);
    expect(screen.getByRole('radio', { name: 'No colour' })).toBeChecked();
  });

  it.each([['No colour'], ['Rose']])('choosing %s again drops invalid text', async (name) => {
    const onInvalidChange = vi.fn();
    const user = userEvent.setup();
    renderWithKit(<WithNone onChange={() => {}} onInvalidChange={onInvalidChange} />);
    const radio = screen.getByRole('radio', { name });
    await user.click(radio);
    const field = screen.getByRole('textbox', { name: 'Colour (hex)' });
    await user.clear(field);
    await user.type(field, '#12');
    await user.click(radio);
    expect(field).toHaveValue(name === 'Rose' ? '#f43f5e' : '');
    expect(onInvalidChange).toHaveBeenLastCalledWith(false);
  });

  it('says when the field starts and stops being invalid', async () => {
    const onInvalidChange = vi.fn();
    const user = userEvent.setup();
    renderWithKit(<WithNone onChange={() => {}} onInvalidChange={onInvalidChange} />);
    const field = screen.getByRole('textbox', { name: 'Colour (hex)' });
    await user.type(field, '#zz');
    expect(onInvalidChange).toHaveBeenLastCalledWith(true);
    await user.clear(field);
    expect(onInvalidChange).toHaveBeenLastCalledWith(false);
  });
});
