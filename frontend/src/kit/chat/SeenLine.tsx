import type { JSX } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { kitTheme } from '../theme/KitProvider';
import { focusRing } from '../theme/states';
import { Icon } from '../display/Icon';
import { Tooltip } from '../overlays/Tooltip';
import { useRowTabIndex } from './rowTabScope';

export interface SeenLineProps {
  /** "Seen by Ava, Ben": cut with an ellipsis when it does not fit. */
  names: string;
  /** "+3": the readers not named; never cut. */
  more?: string | null;
  /** Everyone, for the hover and keyboard-focus tooltip. Only with `onShow`. */
  tip?: string;
  /** A press lists everyone. Without it the line is plain text. */
  onShow?: () => void;
}

const look = (theme: Parameters<typeof kitTheme>[0]) => {
  const { palette } = kitTheme(theme);
  const type = tokens.text.small;
  return {
    display: 'inline-flex',
    alignItems: 'center',
    alignSelf: 'flex-start',
    gap: `${tokens.space.xs}px`,
    maxWidth: '100%',
    minWidth: 0,
    margin: 0,
    padding: 0,
    border: 'none',
    background: 'none',
    color: palette.textSecondary,
    fontFamily: theme.typography.fontFamily,
    fontSize: `${type.size}px`,
    lineHeight: `${type.line}px`,
    textAlign: 'start' as const,
    '& > svg': { flexShrink: 0 },
  };
};

const Line = styled('span')(({ theme }) => look(theme));

const Press = styled('button')(({ theme }) => ({
  ...look(theme),
  position: 'relative',
  cursor: 'pointer',
  borderRadius: `${tokens.radius.sm}px`,
  '@media (hover: hover)': { '&:hover': { textDecoration: 'underline' } },
  '&:focus-visible': focusRing(kitTheme(theme).palette),
  // A finger's target reaches the touch minimum without moving anything.
  '@media (pointer: coarse)': {
    '&::after': {
      content: '""',
      position: 'absolute',
      insetInline: 0,
      top: '50%',
      height: `${tokens.control.md}px`,
      transform: 'translateY(-50%)',
    },
  },
}));

const Names = styled('span')({ minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' });
const More = styled('span')({ flexShrink: 0 });

/** "Seen by" under the reader's own newest message of a DM: an eye, who, and how many more. */
export function SeenLine({ names, more, tip, onShow }: SeenLineProps): JSX.Element {
  const tabIndex = useRowTabIndex();
  const content = (
    <>
      <Icon name="Eye" size="xs" tone="inherit" />
      <Names>{names}</Names>
      {!!more && <More>{more}</More>}
    </>
  );
  if (onShow === undefined) return <Line>{content}</Line>;
  const button = (
    <Press type="button" tabIndex={tabIndex} aria-haspopup="dialog" onClick={onShow}>
      {content}
    </Press>
  );
  return tip === undefined ? button : <Tooltip label={tip}>{button}</Tooltip>;
}
