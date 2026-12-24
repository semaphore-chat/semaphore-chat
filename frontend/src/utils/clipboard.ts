/** Writes text to the clipboard with the Web Clipboard API. */
export async function copyToClipboard(text: string): Promise<void> {
  await navigator.clipboard.writeText(text);
}
