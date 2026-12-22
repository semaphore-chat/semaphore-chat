import { useId, useRef, useState, type JSX, type KeyboardEvent } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { kitTheme } from '../theme/KitProvider';
import { standOutFill, useSurface, type Surface } from '../theme/onSurface';
import { focusRing, interactiveStates } from '../theme/states';
import { transientProps } from '../theme/transientProps';
import { visuallyHidden } from '../theme/a11y';
import { atMedia, media } from '../layout/breakpoints';
import { joinIds, useDescribedBy } from '../overlays/tooltipDescription';
import { useTooltip } from '../overlays/useTooltip';
import { Icon } from '../display/Icon';
import { Text } from '../typography/Text';
import type { IconName } from '../icons/generated';

export type TriStateValue = 'deny' | 'inherit' | 'allow';
export type TriStateChoice = Exclude<TriStateValue, 'inherit'>;

export interface TriStateProps {
  /** Names the group; shown beside the segments unless `labelHidden`. */
  label: string;
  /** Hides the label, description and hint from the eye; they still name and describe the group. */
  labelHidden?: boolean;
  /** What the setting does, under the label. */
  description?: string;
  /** What Inherit comes to here ("Inherit: allowed"), under the label. */
  hint?: string;
  value: TriStateValue;
  onChange: (value: TriStateValue) => void;
  /** The whole control is read-only. */
  disabled?: boolean;
  /** Segments that can be focused but not chosen; `reason` says why. */
  blocked?: TriStateChoice[];
  /** Why segments are blocked, or why the control is disabled. */
  reason?: string;
}

const SEGMENTS: { value: TriStateValue; name: string; icon: IconName }[] = [
  { value: 'deny', name: 'Deny', icon: 'X' },
  { value: 'inherit', name: 'Inherit', icon: 'Minus' },
  { value: 'allow', name: 'Allow', icon: 'Check' },
];

/** A finger: a coarse pointer, or a phone-sized window. */
const TOUCH = atMedia(`(pointer: coarse), ${media.phone}`);

/** The least width the text takes before the segments wrap under it. */
const TEXT_MIN = tokens.control.lg * 3;

const Root = styled('div')({
  display: 'flex',
  flexWrap: 'wrap',
  alignItems: 'center',
  justifyContent: 'flex-end',
  columnGap: `${tokens.space.md}px`,
  rowGap: `${tokens.space.xs}px`,
  // So that stacked rows never touch, segments to segments.
  padding: `${tokens.space.xs}px 0`,
  width: '100%',
  minWidth: 0,
});

const TextColumn = styled('div', {
  shouldForwardProp: transientProps,
})<{ $hidden: boolean }>(({ $hidden }) => ({
  display: 'flex',
  flexDirection: 'column',
  flex: `1 1 ${TEXT_MIN}px`,
  minWidth: 0,
  overflowWrap: 'anywhere',
  ...($hidden && visuallyHidden),
}));

const Group = styled('div', {
  shouldForwardProp: transientProps,
})<{ $on: Surface; $disabled: boolean }>(({ theme, $on, $disabled }) => {
  const { palette } = kitTheme(theme);
  return {
    display: 'inline-flex',
    flexShrink: 0,
    gap: `${tokens.border.hairline}px`,
    borderRadius: `${tokens.radius.full}px`,
    // The gaps show this through as the dividers between segments.
    background: palette.hairline,
    boxShadow: `0 0 0 ${tokens.border.hairline}px ${standOutFill(palette, $on)}`,
    ...($disabled && { opacity: tokens.state.disabled }),
  };
});

interface SegmentProps {
  $on: Surface;
  $value: TriStateValue;
  $selected: boolean;
  $blocked: boolean;
}

const Segment = styled('button', {
  shouldForwardProp: transientProps,
})<SegmentProps>(({ theme, $on, $value, $selected, $blocked }) => {
  const { palette } = kitTheme(theme);
  // Deny, neutral and success roles. `ground` reads on the last two: contrast with `ground` is promised for both.
  const fill = { deny: palette.danger, inherit: palette.textSecondary, allow: palette.positive }[$value];
  const ink = $value === 'deny' ? palette.onDanger : palette.ground;
  const rest = standOutFill(palette, $on);
  const background = $selected ? fill : rest;
  const inert = $blocked;
  return {
    boxSizing: 'border-box',
    position: 'relative',
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    width: `${tokens.control.md}px`,
    height: `${tokens.control.sm}px`,
    [TOUCH]: { width: `${tokens.control.lg}px`, height: `${tokens.control.lg}px` },
    padding: 0,
    border: 'none',
    background,
    color: $selected ? ink : palette.textSecondary,
    cursor: 'pointer',
    transition: `background-color ${tokens.motion.fast}ms`,
    '&:first-of-type': { borderRadius: `${tokens.radius.full}px 0 0 ${tokens.radius.full}px` },
    '&:last-of-type': { borderRadius: `0 ${tokens.radius.full}px ${tokens.radius.full}px 0` },
    ...(!inert &&
      interactiveStates({
        palette,
        under: background,
        hover: $selected ? tokens.state.hoverOnFill : tokens.state.hover,
        pressed: $selected ? tokens.state.pressedOnFill : tokens.state.pressed,
      })),
    // The ring is outside the edge, above the neighbouring segment.
    '&:focus-visible': { ...focusRing(palette), zIndex: 1 },
    '&:disabled': { cursor: 'default', pointerEvents: 'none' },
    ...(inert && { cursor: 'default', '& > *': { opacity: tokens.state.disabled } }),
  };
});

interface SegmentButtonProps extends SegmentProps {
  name: string;
  icon: IconName;
  disabled: boolean;
  tabStop: boolean;
  /** Set on a blocked segment: the reason, shown on hover and focus. */
  reason: string | undefined;
  describedBy: string | undefined;
  onPress: () => void;
}

function SegmentButton({ name, icon, disabled, tabStop, reason, describedBy, onPress, ...look }: SegmentButtonProps) {
  // An icon says little on its own: hovering or keyboard focus names it, or says why it is blocked.
  const tip = useTooltip({ label: reason ?? name, navigationOnly: true, disabled });
  return (
    <>
      <Segment
        type="button"
        role="radio"
        data-value={look.$value}
        aria-label={name}
        aria-checked={look.$selected}
        aria-disabled={look.$blocked || undefined}
        aria-describedby={describedBy}
        tabIndex={tabStop ? 0 : -1}
        disabled={disabled}
        onClick={() => {
          tip.dismiss();
          onPress();
        }}
        {...tip.triggers}
        {...look}
      >
        <Icon name={icon} size="sm" />
      </Segment>
      {tip.tooltip}
    </>
  );
}

/**
 * Deny, inherit or allow one permission: three joined segments that work as a radio group (one Tab stop; the
 * arrows move and select, wrapping). A blocked segment takes focus but cannot be chosen: the reason shows on
 * hover and focus, and under the label once it is pressed (a touch opens no tooltip). The icon, the name of each
 * segment and the filled shape carry the state, not the colour alone.
 */
export function TriState({
  label,
  labelHidden = false,
  description,
  hint,
  value,
  onChange,
  disabled = false,
  blocked = [],
  reason,
}: TriStateProps): JSX.Element {
  const on = useSurface();
  const uid = useId();
  const labelId = `${uid}-label`;
  const descriptionId = `${uid}-description`;
  const hintId = `${uid}-hint`;
  const reasonId = `${uid}-reason`;
  const tooltipId = useDescribedBy(undefined);
  const groupRef = useRef<HTMLDivElement>(null);
  // Set by a press on a blocked segment.
  const [told, setTold] = useState(false);
  const isBlocked = (segment: TriStateValue) => segment !== 'inherit' && blocked.includes(segment);
  // A disabled control cannot be pressed to ask, so its reason always shows.
  const showReason = Boolean(reason) && (disabled || (told && blocked.length > 0));

  const choose = (segment: TriStateValue) => {
    if (isBlocked(segment)) {
      setTold(true);
      return;
    }
    setTold(false);
    if (segment !== value) onChange(segment);
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[event.key];
    if (step === undefined || disabled) return;
    const at = SEGMENTS.findIndex((segment) => segment.value === (event.target as HTMLElement).dataset.value);
    if (at === -1) return;
    event.preventDefault();
    const next = SEGMENTS[(at + step + SEGMENTS.length) % SEGMENTS.length].value;
    groupRef.current?.querySelector<HTMLButtonElement>(`[data-value="${next}"]`)?.focus();
    // Focus reaches a blocked segment (to hear why); the selection stays where it was.
    if (!isBlocked(next)) choose(next);
  };

  return (
    <Root
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setTold(false);
      }}
    >
      <TextColumn $hidden={labelHidden}>
        <span id={labelId}>
          <Text>{label}</Text>
        </span>
        {description !== undefined && (
          <span id={descriptionId}>
            <Text variant="meta" tone="secondary">
              {description}
            </Text>
          </span>
        )}
        {hint !== undefined && (
          <span id={hintId}>
            <Text variant="meta" tone="secondary">
              {hint}
            </Text>
          </span>
        )}
      </TextColumn>
      {/* Radios are native buttons; the group only listens for their arrow keys. */}
      <Group
        ref={groupRef}
        role="radiogroup"
        aria-labelledby={labelId}
        aria-describedby={joinIds(
          description === undefined ? undefined : descriptionId,
          hint === undefined ? undefined : hintId,
          tooltipId,
        )}
        aria-disabled={disabled || undefined}
        onKeyDown={handleKeyDown}
        $on={on}
        $disabled={disabled}
      >
        {SEGMENTS.map((segment) => {
          const segmentBlocked = !disabled && isBlocked(segment.value);
          return (
            <SegmentButton
              key={segment.value}
              name={segment.name}
              icon={segment.icon}
              disabled={disabled}
              tabStop={segment.value === value}
              reason={segmentBlocked ? reason : undefined}
              describedBy={segmentBlocked && reason ? reasonId : segment.value === 'inherit' && hint !== undefined ? hintId : undefined}
              onPress={() => choose(segment.value)}
              $on={on}
              $value={segment.value}
              $selected={segment.value === value}
              $blocked={segmentBlocked}
            />
          );
        })}
      </Group>
      {reason !== undefined && (blocked.length > 0 || disabled) && (
        // Always there for `aria-describedby`; seen once it is asked for. A status, so showing it is announced.
        <ReasonLine id={reasonId} role="status" $shown={showReason}>
          <Text variant="meta" tone="secondary">
            {reason}
          </Text>
        </ReasonLine>
      )}
    </Root>
  );
}

const ReasonLine = styled('div', {
  shouldForwardProp: transientProps,
})<{ $shown: boolean }>(({ $shown }) => ({
  flexBasis: '100%',
  textAlign: 'end',
  overflowWrap: 'anywhere',
  ...(!$shown && visuallyHidden),
}));
