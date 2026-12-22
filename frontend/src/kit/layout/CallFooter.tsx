import type { JSX, ReactNode } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';

const Root = styled('div')({
  boxSizing: 'border-box',
  flex: '0 0 auto',
  alignSelf: 'center',
  width: '100%',
  maxWidth: `${tokens.layout.dialogMd}px`,
  minWidth: 0,
  display: 'flex',
  flexDirection: 'column',
});

/**
 * The call slot of a screen with no islands: a row under the screen, centred and no wider than the wide single
 * column. It takes its own height, so the screen above it shrinks and scrolls and is never covered. Layout only:
 * no surface, no padding, no landmark (the call bar brings its own). Put it after the screen inside an `AppFrame`.
 */
export function CallFooter({ children }: { children: ReactNode }): JSX.Element {
  return <Root data-kit-call-footer="">{children}</Root>;
}
