import {
  useContext,
  useId,
  type AriaAttributes,
  type JSX,
  type MouseEvent,
  type MouseEventHandler,
  type ReactNode,
  type Ref,
} from 'react';
import { joinIds, TooltipDescriptionContext, useDescribedBy } from '../overlays/tooltipDescription';
import { useTooltip } from '../overlays/useTooltip';
import ButtonBase from '@mui/material/ButtonBase';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { kitTheme } from '../theme/KitProvider';
import { interactiveStates } from '../theme/states';
import { BUTTON_PADDING } from './buttonPadding';
import { buttonLook, type ButtonVariant } from './buttonLook';
import { Spinner } from '../display/Spinner';
import { useSurface, type Surface } from '../theme/onSurface';
import { transientProps } from '../theme/transientProps';
import { useRowTabIndex } from '../chat/rowTabScope';

export type { ButtonVariant } from './buttonLook';

export type ButtonSize = 'sm' | 'md' | 'lg';

export interface ButtonProps {
  variant?: ButtonVariant;
  size?: ButtonSize;
  startIcon?: ReactNode;
  fullWidth?: boolean;
  loading?: boolean;
  disabled?: boolean;
  /**
   * Not available right now, but still focusable (unlike `disabled`): it reads
   * as unavailable, looks dimmed and ignores clicks. For a control that must not
   * lose focus while something else works (Cancel in a working ConfirmDialog).
   */
  'aria-disabled'?: boolean;
  type?: 'button' | 'submit';
  onClick?: MouseEventHandler<HTMLButtonElement>;
  /** React 19 plain prop, so a component can anchor a menu or tooltip to the button. */
  ref?: Ref<HTMLButtonElement>;
  id?: string;
  title?: string;
  /**
   * A tooltip, for a button whose content is only an icon or an emoji, or does not say what a press does: as
   * IconButton's. None while what it opens (`aria-expanded`) is showing, and none while disabled.
   */
  tip?: string;
  /**
   * A `text` button on its own line under some text: its words start where the text starts, and its hover
   * fill reaches out to the side.
   */
  flush?: boolean;
  'aria-label'?: AriaAttributes['aria-label'];
  'aria-expanded'?: AriaAttributes['aria-expanded'];
  'aria-haspopup'?: AriaAttributes['aria-haspopup'];
  'aria-controls'?: AriaAttributes['aria-controls'];
  'aria-pressed'?: AriaAttributes['aria-pressed'];
  /** The id of an element that describes the button (a hint beside it). */
  'aria-describedby'?: AriaAttributes['aria-describedby'];
  children: ReactNode;
}

/** Half of what a small button lacks to reach the touch minimum, on each side (as IconButton's). */
const TOUCH_OUTSET = (tokens.control.md - tokens.control.sm) / 2;

interface RootProps {
  $variant: ButtonVariant;
  $size: ButtonSize;
  $fullWidth: boolean;
  $flush: boolean;
  $on: Surface;
}

const Root = styled(ButtonBase, {
  shouldForwardProp: transientProps,
})<RootProps>(({ theme, $variant, $size, $fullWidth, $flush, $on }) => {
  const { palette } = kitTheme(theme);
  const look = buttonLook(palette, $variant, $on);
  const type = $size === 'sm' ? tokens.text.meta : tokens.text.bodyStrong;

  return {
    position: 'relative',
    boxSizing: 'border-box',
    display: $fullWidth ? 'flex' : 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    gap: `${tokens.space.sm}px`,
    height: `${tokens.control[$size]}px`,
    width: $fullWidth ? '100%' : undefined,
    maxWidth: '100%',
    padding: `0 ${BUTTON_PADDING[$size]}px`,
    ...($flush && { marginInlineStart: `-${BUTTON_PADDING[$size]}px` }),
    border: 'none',
    borderRadius: `${tokens.radius.full}px`,
    background: look.background,
    color: look.label,
    fontFamily: theme.typography.fontFamily,
    fontSize: `${type.size}px`,
    lineHeight: `${type.line}px`,
    fontWeight: tokens.text.bodyStrong.weight,
    textTransform: 'none',
    whiteSpace: 'nowrap',
    transition: `background-color ${tokens.motion.fast}ms`,
    ...interactiveStates({
      palette,
      under: look.stateBase,
      hover: look.hover,
      pressed: look.pressed,
    }),
    // A small button keeps its look but gets a touch-sized hit area (as a small IconButton).
    ...($size === 'sm' && {
      '@media (pointer: coarse)': {
        '&::after': {
          content: '""',
          position: 'absolute',
          inset: `${-TOUCH_OUTSET}px`,
        },
      },
    }),
    '&:disabled': {
      opacity: tokens.state.disabled,
      pointerEvents: 'none',
    },
    // Unavailable but focusable: dimmed like disabled, with no hover or pressed layer.
    '&[aria-disabled="true"]:not([aria-busy="true"])': {
      opacity: tokens.state.disabled,
      cursor: 'default',
      '&:hover, &:active': { background: look.background },
    },
    // Busy is an ARIA state, not `disabled`: the button keeps focus and its
    // name, so it must not paint a hover or pressed layer while it works.
    '&[aria-busy="true"]': {
      cursor: 'progress',
      '&:hover, &:active': { background: look.background },
    },
  };
});

const Label = styled('span', {
  shouldForwardProp: transientProps,
})<{ $hidden: boolean }>(({ $hidden }) => ({
  minWidth: 0,
  overflow: 'hidden',
  textOverflow: 'ellipsis',
  opacity: $hidden ? 0 : undefined,
}));

const IconSlot = styled('span')({
  display: 'inline-flex',
  flexShrink: 0,
  alignItems: 'center',
  justifyContent: 'center',
  width: `${tokens.icon.sm}px`,
  height: `${tokens.icon.sm}px`,
});

const SpinnerOverlay = styled('span')({
  position: 'absolute',
  inset: 0,
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
});

/**
 * Pill button. While `loading` it is busy: it keeps focus and its accessible
 * name, ignores clicks and Enter (so a `type="submit"` button cannot submit
 * its form), and shows a spinner in the icon's place, or over the label, so
 * the width never changes. Only `disabled` takes it out of the tab order.
 */
export function Button({
  variant = 'soft',
  size = 'md',
  startIcon,
  fullWidth = false,
  loading = false,
  disabled = false,
  'aria-disabled': unavailable = false,
  type = 'button',
  onClick,
  ref,
  id,
  title,
  tip,
  flush = false,
  'aria-label': ariaLabel,
  'aria-expanded': ariaExpanded,
  'aria-haspopup': ariaHaspopup,
  'aria-controls': ariaControls,
  'aria-pressed': ariaPressed,
  'aria-describedby': ariaDescribedBy,
  children,
}: ButtonProps): JSX.Element {
  const on = useSurface();
  // Inside a message row Tab skips (chat/rowTabScope): not a Tab stop. Elsewhere its natural one.
  const tabIndex = useRowTabIndex();
  const busy = loading && !disabled;
  // Inside a Tooltip that one speaks for the button.
  const wrapped = useContext(TooltipDescriptionContext) !== null;
  const hint = useTooltip({
    label: wrapped ? undefined : tip,
    blocked: disabled || ariaExpanded === true || ariaExpanded === 'true',
    navigationOnly: true,
    disabled,
  });
  // As IconButton's: a `tip` that says more than the name describes the button all the time.
  const tipId = useId();
  const description = !wrapped && tip !== (ariaLabel ?? children) ? tip : undefined;
  const describedBy = joinIds(useDescribedBy(ariaDescribedBy), description === undefined ? undefined : tipId);
  // Disabled wins over loading: a disabled button shows no spinner.
  const spinnerInIconSlot = busy && startIcon !== undefined;
  const spinnerOverLabel = busy && startIcon === undefined;

  const handleClick = (event: MouseEvent<HTMLButtonElement>) => {
    if (!unavailable) hint.dismiss();
    if (busy || unavailable) {
      // Cancelling the click also cancels the submit a type="submit" button
      // would trigger, by mouse or by Enter in a field of the same form.
      event.preventDefault();
      return;
    }
    onClick?.(event);
  };

  return (
    <>
      <Root
        ref={ref}
        type={type}
        disabled={disabled}
        tabIndex={tabIndex}
        onClick={handleClick}
        aria-disabled={busy || (unavailable && !disabled) || undefined}
        aria-busy={busy || undefined}
        aria-label={ariaLabel}
        aria-expanded={ariaExpanded}
        aria-haspopup={ariaHaspopup}
        aria-controls={ariaControls}
        aria-pressed={ariaPressed}
        aria-describedby={describedBy}
        id={id}
        title={title}
        {...(tip !== undefined && hint.triggers)}
        disableRipple
        $variant={variant}
        data-kit-button={size}
        $size={size}
        $fullWidth={fullWidth}
        $flush={flush}
        $on={on}
      >
        {startIcon !== undefined && (
          <IconSlot>{spinnerInIconSlot ? <Spinner size="sm" /> : startIcon}</IconSlot>
        )}
        <Label $hidden={spinnerOverLabel}>{children}</Label>
        {spinnerOverLabel && (
          <SpinnerOverlay>
            <Spinner size="sm" />
          </SpinnerOverlay>
        )}
      </Root>
      {description !== undefined && (
        <span id={tipId} hidden>
          {description}
        </span>
      )}
      {hint.tooltip}
    </>
  );
}
