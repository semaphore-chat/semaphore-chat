import type { JSX, ReactNode } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { kitTheme } from '../theme/KitProvider';
import { standOutFill, SurfaceContext, useSurface, type Surface } from '../theme/onSurface';
import { transientProps } from '../theme/transientProps';
import { Icon } from '../display/Icon';
import type { IconName } from '../icons/generated';

export type ChatLineTone = 'accent' | 'warning' | 'neutral';

export interface ChatLineProps {
  /** What happened, or what the card is about. */
  title: string;
  /** A sentence or two under it. */
  text?: string;
  icon?: IconName;
  /** `accent` (default), `warning`, or `neutral` for a plain note. The words always say it too. */
  tone?: ChatLineTone;
  /** `line` (default): the title between two rules (none when `neutral`), across the conversation. `card`: a filled block. */
  variant?: 'line' | 'card';
  /** The buttons under the text (a card's ways out), as direct children. */
  children?: ReactNode;
}

const Root = styled('div', { shouldForwardProp: transientProps })<{ $card: boolean; $on: Surface }>(
  ({ theme, $card, $on }) => {
    const { palette } = kitTheme(theme);
    return {
      boxSizing: 'border-box',
      display: 'flex',
      flexDirection: 'column',
      alignItems: 'center',
      gap: `${tokens.space.xs}px`,
      minWidth: 0,
      textAlign: 'center',
      overflowWrap: 'anywhere',
      fontFamily: theme.typography.fontFamily,
      color: palette.textSecondary,
      fontSize: `${tokens.text.meta.size}px`,
      lineHeight: `${tokens.text.meta.line}px`,
      margin: `${tokens.space.sm}px ${tokens.space.md}px`,
      ...($card && {
        padding: `${tokens.space.lg}px`,
        borderRadius: `${tokens.radius.card}px`,
        background: standOutFill(palette, $on),
      }),
    };
  },
);

const Title = styled('div', { shouldForwardProp: transientProps })<{ $tone: ChatLineTone; $card: boolean }>(
  ({ theme, $tone, $card }) => {
    const { palette } = kitTheme(theme);
    const ink = { accent: palette.accent, warning: palette.warning, neutral: palette.textSecondary }[$tone];
    const rule = {
      content: '""',
      flex: '1 1 auto',
      minWidth: `${tokens.space.sm}px`,
      height: `${tokens.border.hairline}px`,
      background: ink,
    };
    return {
      display: 'flex',
      alignItems: 'center',
      justifyContent: 'center',
      alignSelf: 'stretch',
      gap: `${tokens.space.sm}px`,
      color: $card ? palette.text : ink,
      fontSize: `${tokens.text.bodyStrong.size}px`,
      lineHeight: `${tokens.text.bodyStrong.line}px`,
      fontWeight: tokens.text.bodyStrong.weight,
      // A plain note has no rules: it is usually a sentence, which wraps
      ...(!$card && $tone !== 'neutral' && { '&::before': rule, '&::after': rule }),
    };
  },
);

/**
 * The card's controls: side by side where all fit on one line, else one under another, each as wide as the card's
 * inside.
 */
const Actions = styled('div')({
  display: 'flex',
  flexWrap: 'wrap',
  justifyContent: 'center',
  gap: `${tokens.space.sm}px`,
  width: 'fit-content',
  maxWidth: '100%',
  marginTop: `${tokens.space.md}px`,
  '& > *': { flex: '1 1 auto' },
});

const Words = styled('span')({ display: 'inline-flex', alignItems: 'center', gap: `${tokens.space.xs}px`, minWidth: 0 });

/**
 * Something that happened to a conversation, or something about it, between its messages: a centred title with an
 * optional sentence. Plain content: it is read in order with the messages.
 */
export function ChatLine({ title, text, icon, tone = 'accent', variant = 'line', children }: ChatLineProps): JSX.Element {
  const on = useSurface();
  const card = variant === 'card';
  return (
    <Root $card={card} $on={on}>
      <SurfaceContext value={card ? (on === 'fill' ? 'surface' : 'fill') : on}>
        <Title $tone={tone} $card={card}>
          <Words>
            {icon !== undefined && <Icon name={icon} size="sm" tone={tone === 'neutral' ? 'secondary' : tone} />}
            {title}
          </Words>
        </Title>
        {text !== undefined && <div>{text}</div>}
        {children && <Actions>{children}</Actions>}
      </SurfaceContext>
    </Root>
  );
}
