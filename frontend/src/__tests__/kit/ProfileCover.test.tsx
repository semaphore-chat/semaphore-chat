import { describe, expect, it } from 'vitest';
import { screen } from '@testing-library/react';
import { ProfileCover } from '../../kit';
import { renderWithKit } from '../test-utils/renderWithKit';

describe('ProfileCover', () => {
  it('draws the banner picture as decoration and the avatar beside nothing the reader hears twice', () => {
    const { container } = renderWithKit(<ProfileCover name="Aiko" colour="#ff8800" bannerSrc="blob:banner" avatarSrc="blob:avatar" />);
    const banner = container.querySelector('img[src="blob:banner"]');
    expect(banner).toHaveAttribute('alt', '');
    // No presence: the avatar is decorative (the caller shows the name under the cover).
    expect(screen.queryByRole('img', { name: /Aiko/ })).toBeNull();
  });

  it('with a presence the avatar is named with it', () => {
    renderWithKit(<ProfileCover name="Aiko" presence="online" />);
    expect(screen.getByRole('img', { name: 'Aiko, online' })).toBeInTheDocument();
  });

  it('without a banner picture there is no image, only the colour', () => {
    const { container } = renderWithKit(<ProfileCover name="Aiko" colour="#ff8800" />);
    expect(container.querySelector('[data-kit-profile-cover] img')).toBeNull();
  });
});
