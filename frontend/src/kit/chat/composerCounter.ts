/**
 * The counter's spoken words (native `ComposerCounter::spoken`): "212 characters left", "27 characters over the
 * limit".
 */
export function counterSpoken(remaining: number): string {
  if (remaining === 1) return '1 character left';
  if (remaining >= 0) return `${remaining} characters left`;
  if (remaining === -1) return '1 character over the limit';
  return `${-remaining} characters over the limit`;
}
