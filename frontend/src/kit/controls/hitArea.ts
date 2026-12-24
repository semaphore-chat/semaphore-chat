import { tokens } from '../../theme/generated/tokens';

/**
 * Touch targets (#941): on a coarse pointer a control under `layout.touchTarget` takes presses a little past its drawn
 * edge (its `::after`). Containers use these to keep two such areas apart.
 */
type HitSize = 'sm' | 'md' | 'lg';

/** Half of what a control lacks to reach the touch minimum, on each side (nothing for one that reaches it). */
export const touchOutset = (size: HitSize): number => Math.max(0, (tokens.layout.touchTarget - tokens.control[size]) / 2);

const SHORT = ['sm', 'md'] as const;

/**
 * Margins for IconButtons side by side in a slot with a `gap`, any mix of sizes. `~` also matches a button further
 * along, so the wider margins come last and win: there is never less room than two neighbours need.
 */
export function hitSpacing(gap: number): Record<string, { marginInlineStart: string }> {
  return Object.fromEntries(
    SHORT.flatMap((before) => SHORT.map((after) => ({ before, after, margin: touchOutset(before) + touchOutset(after) - gap })))
      .filter(({ margin }) => margin > 0)
      .sort((a, b) => a.margin - b.margin)
      .map(({ before, after, margin }) => [
        `& [data-kit-hit="${before}"] ~ [data-kit-hit="${after}"]`,
        { marginInlineStart: `${margin}px` },
      ]),
  );
}
