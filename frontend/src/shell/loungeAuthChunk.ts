/**
 * The one loader of the Lounge auth screens' chunk, shared by `loungeAuthLazy` so every attempt
 * resolves to the same module request. Kept apart from the signed-in shell's chunk: signing in must
 * never load the shell, and the shell must never load this one.
 */
export const loadLoungeAuth = () => import('./lounge/auth/LoungeAuthRoot');
