import { useId, type JSX, type ReactNode } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { Card } from '../surfaces/Card';
import { transientProps } from '../theme/transientProps';
import { Text } from '../typography/Text';
import { AppFrame } from './AppFrame';
import { isPresent } from './present';

export interface SingleColumnProps {
  /** Shown above the title in the heading text style: a wordmark or the instance's name. */
  brand?: ReactNode;
  /** The page's heading and the name of the main landmark. */
  title: string;
  /** A line under the title, above the content. */
  lead?: ReactNode;
  children: ReactNode;
  /** A block at the foot of the card, such as "Forgot your password?" or a link to register. */
  footer?: ReactNode;
  /** `form` (400 px) for one short form; `wide` (560 px) for a form with more beside it. */
  width?: 'form' | 'wide';
}

const COLUMN_WIDTH = {
  form: tokens.layout.dialogSm,
  wide: tokens.layout.dialogMd,
} as const;

/** Takes what the frame has left and scrolls it; the column's auto margins centre it while it fits. */
const Scroll = styled('div')({
  boxSizing: 'border-box',
  flex: '1 1 0',
  minHeight: 0,
  overflowY: 'auto',
  overflowX: 'hidden',
  overscrollBehavior: 'contain',
  display: 'flex',
  flexDirection: 'column',
  padding: `${tokens.space.xl}px 0`,
});

/**
 * The screen's one column. `margin: auto` centres it in the free room and gives way when it is taller, so the
 * card scrolls instead of being cropped. The frame's gutter is the phone's 16 px side margin.
 */
const Column = styled('main', { shouldForwardProp: transientProps })<{ $width: keyof typeof COLUMN_WIDTH }>(
  ({ $width }) => ({
    boxSizing: 'border-box',
    width: '100%',
    maxWidth: `${COLUMN_WIDTH[$width]}px`,
    margin: 'auto',
    minWidth: 0,
    display: 'flex',
    flexDirection: 'column',
  }),
);

const Title = styled('h1')({
  margin: 0,
  font: 'inherit',
});

/**
 * One centred card: the sign-in screen, or a short task before the app (a password reset, a first-run name).
 * AppFrame holds the ground; a scrolling region centres the card while it fits and scrolls it when it does not.
 * The card is the screen's `main`, named by its `title` heading, and carries the toast anchor. At a phone it
 * takes the width the frame leaves (its gutter on each side); `form` and `wide` cap it at 400 and 560 px.
 */
export function SingleColumn({
  brand,
  title,
  lead,
  children,
  footer,
  width = 'form',
}: SingleColumnProps): JSX.Element {
  const titleId = useId();
  return (
    <AppFrame>
      {/* The anchor is the visible region, not the column inside it: a tall card (or the keyboard up) would put
          the column's bottom off-screen, and toasts with it. */}
      <Scroll data-kit-toast-anchor="">
        <Column
          $width={width}
          data-width={width}
          aria-labelledby={titleId}
        >
          <Card padding="lg">
            {isPresent(brand) && (
              <Text variant="title" as="div">
                {brand}
              </Text>
            )}
            <Title id={titleId}>
              <Text variant="title" as="span">
                {title}
              </Text>
            </Title>
            {isPresent(lead) && (
              <Text variant="body" tone="secondary" as="p">
                {lead}
              </Text>
            )}
            {children}
            {isPresent(footer) && <footer>{footer}</footer>}
          </Card>
        </Column>
      </Scroll>
    </AppFrame>
  );
}
