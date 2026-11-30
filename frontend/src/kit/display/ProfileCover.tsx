import type { JSX } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { kitTheme } from '../theme/KitProvider';
import { tintBase, useSurface, type Surface } from '../theme/onSurface';
import { transientProps } from '../theme/transientProps';
import { Avatar, type Presence } from './Avatar';

export interface ProfileCoverProps {
  /** Whose profile: the avatar's initials when there is no picture. The name itself is shown by the caller, under the cover. */
  name: string;
  /** The person's colour (`personColour(id)`): the avatar's fill, and the banner's when there is no banner picture. */
  colour?: string;
  /** The avatar picture. */
  avatarSrc?: string;
  /** The banner picture, drawn to cover the banner (cropped to its shape: 3:1, wider in a wide island). */
  bannerSrc?: string;
  presence?: Presence;
}

/** The avatar's size, and how far it hangs below the banner: half of it plus its ring. */
const AVATAR = tokens.avatar.xl;
const RING = tokens.space.xs;

const Root = styled('div')({
  position: 'relative',
  minWidth: 0,
  paddingBottom: `${AVATAR / 2 + RING}px`,
});

const Banner = styled('div', { shouldForwardProp: transientProps })<{ $colour: string | undefined }>(({ theme, $colour }) => {
  const { palette } = kitTheme(theme);
  return {
    aspectRatio: '3 / 1',
    width: '100%',
    // In a wide island (Settings > Profile's preview) the banner stays a strip instead of a wall: never taller than a
    // 3:1 banner a small dialog wide.
    maxHeight: `${tokens.layout.dialogSm / 3}px`,
    borderRadius: `${tokens.radius.card}px`,
    overflow: 'hidden',
    background: $colour ?? palette.fill,
  };
});

const BannerPicture = styled('img')({
  display: 'block',
  width: '100%',
  height: '100%',
  objectFit: 'cover',
});

/** The avatar's ring, in the colour of what the cover sits on, so the avatar reads as standing in front of the banner. */
const AvatarRing = styled('div', { shouldForwardProp: transientProps })<{ $on: Surface }>(({ theme, $on }) => {
  const { palette } = kitTheme(theme);
  return {
    position: 'absolute',
    insetInlineStart: `${tokens.space.lg}px`,
    bottom: 0,
    display: 'flex',
    padding: `${RING}px`,
    borderRadius: `${tokens.radius.full}px`,
    background: tintBase(palette, $on),
  };
});

/**
 * The top of a person's profile: their banner (or their colour when they have none) with their avatar standing on its
 * lower edge. The caller shows the name and handle under it, so the banner names nothing and the avatar is decorative,
 * unless it carries a presence: then it is named with it ("Aiko, online"), as every kit Avatar with one.
 */
export function ProfileCover({ name, colour, avatarSrc, bannerSrc, presence }: ProfileCoverProps): JSX.Element {
  const on = useSurface();
  return (
    <Root data-kit-profile-cover="">
      <Banner $colour={colour}>{bannerSrc !== undefined && <BannerPicture src={bannerSrc} alt="" />}</Banner>
      <AvatarRing $on={on}>
        <Avatar decorative={presence === undefined} name={name} colour={colour} size="xl" presence={presence} src={avatarSrc} />
      </AvatarRing>
    </Root>
  );
}
