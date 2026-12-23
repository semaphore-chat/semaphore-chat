import type { JSX, ReactNode } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { transientProps } from '../theme/transientProps';

export interface CardGridProps {
  children: ReactNode;
  /**
   * The narrowest a cell may be, from the tokens. Leave it out for three small controls' width: two cells on a
   * phone, more as the content grows (a dashboard's stat tiles).
   */
  minColumn?: number;
  /** `wide`: cards with a picture or video (a left column wide at the least), one a row on a phone. */
  columns?: 'wide';
}

const Root = styled('div', { shouldForwardProp: transientProps })<{ $min: number }>(({ $min }) => ({
  display: 'grid',
  // `min()`: a column narrower than a card's minimum holds one card, not an overflow.
  gridTemplateColumns: `repeat(auto-fill, minmax(min(${$min}px, 100%), 1fr))`,
  gap: `${tokens.space.sm}px`,
  minWidth: 0,
}));

/**
 * Cards in a grid that fills the width it is given: two a row on a phone, three or more in a wider island. The cells
 * are the caller's (a Card, a stat tile): the grid only decides how many fit and the gap between them.
 */
export function CardGrid({ children, columns, minColumn }: CardGridProps): JSX.Element {
  const min = minColumn ?? (columns === 'wide' ? tokens.layout.leftColumn : tokens.control.lg * 3);
  return <Root $min={min}>{children}</Root>;
}
