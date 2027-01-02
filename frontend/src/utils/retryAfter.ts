/** The longest of `Retry-After` and the named throttlers' `Retry-After-<name>`, in ms. */
export function retryAfterMs(headers: Headers): number | null {
  let longest: number | null = null;
  headers.forEach((value, name) => {
    if (name !== 'retry-after' && !name.startsWith('retry-after-')) return;
    const seconds = Number(value.trim());
    if (value.trim() !== '' && Number.isFinite(seconds) && seconds >= 0) {
      longest = Math.max(longest ?? 0, seconds * 1000);
    }
  });
  return longest;
}
