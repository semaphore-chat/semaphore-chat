/**
 * "Signed in as …" after signing in with a code: said by the shell once it is up, because the sign-in screen is
 * gone by then. It is how someone notices a code that put them in another person's account.
 */
let name: string | null = null;

export function setCodeSignInName(next: string | null): void {
  name = next;
}

/** The name, once. */
export function takeCodeSignInName(): string | null {
  const taken = name;
  name = null;
  return taken;
}
