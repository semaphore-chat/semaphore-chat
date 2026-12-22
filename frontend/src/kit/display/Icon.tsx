import { createElement, type JSX, type SVGProps } from 'react';
import { styled } from '@mui/material/styles';
import { iconNodes, type IconName } from '../icons/generated';
import { tokens } from '../../theme/generated/tokens';
import { kitTheme } from '../theme/KitProvider';
import { useSurface, type Surface } from '../theme/onSurface';
import { transientProps } from '../theme/transientProps';
import { useTooltip } from '../overlays/useTooltip';

export type IconSize = keyof typeof tokens.icon;

export type IconTone =
  | 'inherit'
  | 'default'
  | 'secondary'
  | 'dim'
  | 'accent'
  | 'danger'
  | 'positive'
  | 'warning';

export interface IconProps {
  name: IconName;
  size?: IconSize;
  tone?: IconTone;
  label?: string;
  /**
   * Hover words for a mark that means something on its own, when its name is said elsewhere (hidden text, the row
   * around it). A labelled icon shows its label without this.
   */
  tip?: string;
}

interface RootProps {
  $tone: IconTone;
  $on: Surface;
}

const NEUTRAL: ReadonlySet<IconTone> = new Set(['default', 'secondary', 'dim', 'accent']);

const Root = styled('svg', {
  shouldForwardProp: transientProps,
})<RootProps>(({ theme, $tone, $on }) => {
  const { palette } = kitTheme(theme);
  const tones: Record<Exclude<IconTone, 'inherit'>, string> = {
    default: palette.text,
    secondary: palette.textSecondary,
    dim: palette.textDim,
    accent: palette.accentText,
    danger: palette.danger,
    positive: palette.positive,
    warning: palette.warning,
  };
  return {
    flexShrink: 0,
    // inherit leaves `color` unset, so the icon paints the text it sits in. On the accent pill the
    // neutral and accent tones read as the on-accent ink; status tones keep their meaning.
    ...($tone === 'inherit'
      ? {}
      : { color: $on === 'accent' && NEUTRAL.has($tone) ? palette.onAccent : tones[$tone] }),
  };
});

/**
 * A Lucide icon from the generated set, sized by `tokens.icon` and toned by the
 * palette. Decorative by default (hidden from assistive technology); give it a
 * `label` only when nothing around it names it. A labelled icon (or one with a
 * `tip`) says so on hover.
 */
export function Icon({ name, size = 'md', tone = 'inherit', label, tip }: IconProps): JSX.Element {
  const on = useSurface();
  const nodes = iconNodes[name];
  const dimension = tokens.icon[size];
  // An empty or whitespace-only label names nothing; the icon stays decorative.
  const accessibility: SVGProps<SVGSVGElement> = label?.trim()
    ? { role: 'img', 'aria-label': label }
    : { 'aria-hidden': true, focusable: 'false' };

  const words = tip?.trim() || label?.trim();
  const draw = (hover?: HoverTriggers): JSX.Element => (
    <Root
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
      width={dimension}
      height={dimension}
      $tone={tone}
      $on={on}
      {...accessibility}
      {...hover}
    >
      {nodes.map(([tag, attrs], index) =>
        // The generator writes shape elements only (see iconsGenerated.test.ts);
        // the tag is a literal, so create the element instead of a component per icon.
        createElement(tag, { key: index, ...attrs } as SVGProps<SVGSVGElement>),
      )}
    </Root>
  );
  // Only an icon with words pays for a tooltip: most are decoration, many to a screen.
  return words ? <Tipped words={words}>{draw}</Tipped> : draw();
}

type HoverTriggers = Pick<ReturnType<typeof useTooltip>['triggers'], 'onPointerEnter' | 'onPointerLeave'>;

function Tipped({ words, children }: { words: string; children: (hover: HoverTriggers) => JSX.Element }): JSX.Element {
  const { triggers, tooltip } = useTooltip({ label: words });
  return (
    <>
      {children({ onPointerEnter: triggers.onPointerEnter, onPointerLeave: triggers.onPointerLeave })}
      {tooltip}
    </>
  );
}
