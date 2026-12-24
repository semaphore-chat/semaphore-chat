/**
 * Plain DOM query/mutation helpers used by `interactions.tsx`'s
 * `ClickOnMount`-family components. Split into their own file (no React
 * components here) so that file can stay component-only — mixing the two
 * trips `react-refresh/only-export-components`.
 */

/** Find a `<button>` whose visible text matches `pattern`. */
export function findButtonByText(pattern: RegExp): HTMLElement | null {
  const buttons = Array.from(document.querySelectorAll('button'));
  return buttons.find((b) => pattern.test(b.textContent ?? '')) ?? null;
}

/**
 * Set a controlled `<textarea>`'s value and fire the native `input` event
 * React listens for (the plain `element.value = ...` assignment alone is
 * swallowed by React's controlled-input tracking, hence the native setter).
 */
export function typeIntoTextarea(text: string): boolean {
  const textarea = document.querySelector('textarea') as HTMLTextAreaElement | null;
  if (!textarea) return false;
  const setter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value')?.set;
  setter?.call(textarea, text);
  textarea.dispatchEvent(new Event('input', { bubbles: true }));
  return true;
}
