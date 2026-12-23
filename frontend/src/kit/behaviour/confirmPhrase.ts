/**
 * The typed confirmation's rule, the same in every client (`design/guide/components.md`, ConfirmDialog): `typed`
 * confirms `phrase` when it is the same text, case and accents included; spaces around either don't count. An empty
 * phrase is never confirmed.
 */
export function confirmsPhrase(typed: string, phrase: string): boolean {
  const wanted = phrase.trim();
  return wanted !== '' && typed.trim() === wanted;
}
