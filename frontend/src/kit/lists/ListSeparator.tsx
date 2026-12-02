import type { JSX } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { kitTheme } from '../theme/KitProvider';
import { tintBase, useSurface, type Surface } from '../theme/onSurface';
import { transientProps } from '../theme/transientProps';

export type ListSeparatorVariant = 'day' | 'unread';

export interface ListSeparatorProps {
  /**
   * `day`: a hairline with the day's name centred on it ("Today", "Monday 3 March"). `unread`: an accent line with its
   * name at the end, above the first message not read yet ("New").
   */
  variant: ListSeparatorVariant;
  /** The visible name, and the separator's name. */
  label: string;
}

/**
 * The height a separator draws: the text line (16px) and `space.2xs` above and below it. What the
 * list reserves for it is exactly this.
 */
export const LIST_SEPARATOR_HEIGHT = tokens.text.small.line + 2 * tokens.space['2xs'];

const Root = styled('div', { shouldForwardProp: transientProps })<{ $variant: ListSeparatorVariant }>(
  ({ $variant }) => ({
    display: 'flex',
    alignItems: 'center',
    minWidth: 0,
    width: '100%',
    boxSizing: 'border-box',
    padding: `${tokens.space['2xs']}px ${tokens.space.md}px`,
    // The unread rule ends at its name; the day's runs on the other side of it too.
    justifyContent: $variant === 'day' ? 'flex-start' : 'flex-end',
  }),
);

const Rule = styled('div', { shouldForwardProp: transientProps })<{ $variant: ListSeparatorVariant }>(
  ({ theme, $variant }) => {
    const { palette } = kitTheme(theme);
    return {
      flex: '1 1 auto',
      minWidth: 0,
      height: `${tokens.border.hairline}px`,
      background: $variant === 'day' ? palette.hairline : palette.accent,
    };
  },
);

const Name = styled('span', { shouldForwardProp: transientProps })<{ $variant: ListSeparatorVariant; $on: Surface }>(
  ({ theme, $variant, $on }) => {
    const { palette } = kitTheme(theme);
    const type = $variant === 'day' ? tokens.text.small : tokens.text.tag;
    return {
      flex: '0 1 auto',
      minWidth: 0,
      overflow: 'hidden',
      textOverflow: 'ellipsis',
      whiteSpace: 'nowrap',
      boxSizing: 'border-box',
      // The layer itself behind the name only: the rule breaks around it.
      padding: `0 ${tokens.space.sm}px`,
      background: tintBase(palette, $on),
      color: $variant === 'day' ? palette.textSecondary : palette.accent,
      fontFamily: theme.typography.fontFamily,
      fontSize: `${type.size}px`,
      lineHeight: `${type.line}px`,
      fontWeight: tokens.text.bodyStrong.weight,
    };
  },
);

/**
 * A break in a list of messages: where a new day starts, or where the unread messages start. It is a
 * `separator` named by its label, so a screen reader moving through the list hears "Today" or "New".
 */
export function ListSeparator({ variant, label }: ListSeparatorProps): JSX.Element {
  const on = useSurface();
  return (
    <Root role="separator" aria-label={label} $variant={variant}>
      <Rule aria-hidden="true" $variant={variant} />
      <Name aria-hidden="true" $variant={variant} $on={on}>
        {label}
      </Name>
      {variant === 'day' && <Rule aria-hidden="true" $variant={variant} />}
    </Root>
  );
}
