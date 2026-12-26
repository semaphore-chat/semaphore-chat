import { describe, expect, it } from 'vitest';
import { render } from '@testing-library/react';
import { namedThemes } from '@semaphore-chat/shared';
import { KitProvider, NameColourPreview } from '../../kit';

const of = (id: string) => namedThemes.find((theme) => theme.id === id)!.palette;

describe('NameColourPreview', () => {
  it('draws each mode in its own palette, whichever is on', () => {
    const palettes = { dark: of('ember'), light: of('lemonade') };
    const { container } = render(
      <KitProvider base="#8e75ff" mode="dark" intensity="minimal" palettes={palettes}>
        <NameColourPreview name="dropbear" colour={null} />
      </KitProvider>,
    );
    for (const mode of ['dark', 'light'] as const) {
      const card = container.querySelector(`[data-preview-mode="${mode}"]`)!;
      expect(card).toHaveStyle({ background: palettes[mode].surface });
      expect(card.querySelector('[data-preview-name]')).toHaveStyle({ color: palettes[mode].text });
    }
  });
});
