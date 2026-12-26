import { describe, it, expect, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { namedThemes } from '@semaphore-chat/shared';
import { AppFrame, Island, KitProvider, ThemeGrid } from '../../kit';
import type { Palette } from '../../theme/derive/derivePalette';

const theme = (id: string) => namedThemes.find((one) => one.id === id)!;
const options = ['ember', 'chalkboard'].map((id) => ({
  value: id,
  name: theme(id).name,
  line: theme(id).line,
  highContrast: theme(id).highContrast,
  palette: theme(id).palette,
}));

function draw(node: React.ReactNode, palette?: Palette) {
  return render(
    <KitProvider
      base="#8e75ff"
      mode="dark"
      intensity="minimal"
      palettes={palette && { dark: palette, light: palette }}
    >
      {node}
    </KitProvider>,
  );
}

describe('ThemeGrid', () => {
  it('is a named radio group whose tiles read name, then line, then high contrast', () => {
    draw(<ThemeGrid label="Dark themes" value="ember" onChange={() => {}} options={options} />);
    expect(screen.getByRole('radiogroup', { name: 'Dark themes' })).toBeInTheDocument();
    expect(screen.getByRole('radio', { name: 'Ember' })).toBeChecked();
    expect(screen.getByRole('radio', { name: 'Chalkboard' })).toHaveAccessibleDescription(
      `${theme('chalkboard').line} High contrast.`,
    );
  });

  it('picks by click and by arrow key', async () => {
    const onChange = vi.fn();
    const user = userEvent.setup();
    draw(<ThemeGrid label="Dark themes" value="ember" onChange={onChange} options={options} />);
    await user.click(screen.getByRole('radio', { name: 'Chalkboard' }));
    expect(onChange).toHaveBeenLastCalledWith('chalkboard');
    onChange.mockClear();
    screen.getByRole('radio', { name: 'Ember' }).focus();
    await user.keyboard('{ArrowRight}');
    expect(onChange).toHaveBeenCalledWith('chalkboard');
  });
});

describe('the frame and the island edge', () => {
  const frameOf = (palette?: Palette) => {
    const { container } = draw(
      <AppFrame>
        <Island>content</Island>
      </AppFrame>,
      palette,
    );
    const frame = container.querySelector('[data-kit-toast-frame]')!;
    return { frame: getComputedStyle(frame), island: getComputedStyle(container.querySelector('section')!) };
  };

  it('a derived palette paints a solid frame and no island outline', () => {
    const { frame, island } = frameOf();
    expect(frame.background).not.toContain('gradient');
    expect(island.borderStyle).toBe('none');
  });

  it('a two-color theme paints a gradient, a high contrast one an outline', () => {
    expect(frameOf(theme('northern-lights').palette).frame.background).toContain('linear-gradient(180deg');
    expect(frameOf(theme('chalkboard').palette).island.borderStyle).toBe('solid');
  });
});
