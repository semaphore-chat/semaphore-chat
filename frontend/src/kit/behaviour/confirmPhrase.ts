// One set of edge spaces in every client: Unicode White_Space and U+FEFF. `String.trim` would keep U+0085.
const EDGE_SPACE = /^[\p{White_Space}\uFEFF]+|[\p{White_Space}\uFEFF]+$/gu;

export function trimPhrase(text: string): string {
  return text.replace(EDGE_SPACE, '');
}

/**
 * The typed confirmation's rule, the same in every client (`design/guide/components.md`, ConfirmDialog): `typed`
 * confirms `phrase` when it is the same text, case and accents included; spaces around either don't count. An empty
 * phrase is never confirmed.
 */
export function confirmsPhrase(typed: string, phrase: string): boolean {
  const wanted = trimPhrase(phrase);
  return wanted !== '' && trimPhrase(typed) === wanted;
}
