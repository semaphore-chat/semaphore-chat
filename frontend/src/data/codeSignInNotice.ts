/**
 * "Signed in as …" after signing in with a code: said by the shell once it is up, because the sign-in screen is
 * gone by then. It is how someone notices a code that put them in another person's account.
 */
import { useEffect, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { userControllerGetProfileOptions } from '../api-client/@tanstack/react-query.gen';
import { accountName } from './deviceLinkWords';

/** `name` is null when the sign-in got none: the shell asks for the profile until it has one. */
export interface CodeSignInNotice {
  name: string | null;
}

let notice: CodeSignInNotice | null = null;

export function setCodeSignInNotice(next: CodeSignInNotice | null): void {
  notice = next;
}

/** The notice, once. */
export function takeCodeSignInNotice(): CodeSignInNotice | null {
  const taken = notice;
  notice = null;
  return taken;
}

/** The account to name, once it is known; null when no code sign-in led here. */
export function useCodeSignInName(): string | null {
  const [name, setName] = useState<string | null>(null);
  const [wanted, setWanted] = useState(false);
  useEffect(() => {
    const taken = takeCodeSignInNotice();
    if (taken === null) return;
    if (taken.name === null) setWanted(true);
    else setName(taken.name);
  }, []);
  const profile = useQuery({ ...userControllerGetProfileOptions(), enabled: wanted, retry: true });
  if (name !== null || !wanted || !profile.data) return name;
  return accountName(profile.data.username, profile.data.displayName);
}
