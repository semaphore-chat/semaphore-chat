import { useEffect } from 'react';
import { useToasts } from '../../../kit';
import { useCodeSignInName } from '../../../data/codeSignInNotice';
import { NOTICE_OK, signedInAs } from '../../../data/deviceLinkWords';

/** After signing in with a code: whose account this is. With an action it stays the kit's longest. */
export function useCodeSignInToast(): void {
  const toasts = useToasts();
  const name = useCodeSignInName();
  useEffect(() => {
    if (name === null) return;
    const action = { label: NOTICE_OK, onAction: () => {} };
    toasts.show({ id: 'code-sign-in', message: signedInAs(name), tone: 'positive', action });
  }, [name, toasts]);
}
