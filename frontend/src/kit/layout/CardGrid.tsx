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
}

const Root = styled('div', { shouldForwardProp: transientProps })<{ $min: number }>(({ $min }) => ({
  display: 'grid',
  gridTemplateColumns: `repeat(auto-fill, minmax(${$min}px, 1fr))`,
  gap: `${tokens.space.sm}px`,
  minWidth: 0,
}));

/**
 * Cards in a grid that fills the width it is given: two a row on a phone, three or more in a wider island. The cells
 * are the caller's (a Card, a stat tile): the grid only decides how many fit and the gap between them.
 */
export function CardGrid({ children, minColumn = tokens.control.lg * 3 }: CardGridProps): JSX.Element {
  return <Root $min={minColumn}>{children}</Root>;
}
