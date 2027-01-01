import { useEffect } from 'react';
import { useToasts, type ToastRequest } from '../../kit';
import { tokens } from '../../theme/generated/tokens';

/** Shows `request` on mount and again before its timer ends, so it stays for a screenshot; dismissed on unmount. */
export function HeldToast({ request }: { request: ToastRequest & { id: string } }): null {
  const toasts = useToasts();
  useEffect(() => {
    toasts.show(request);
    const again = setInterval(() => toasts.show(request), tokens.motion.toast / 2);
    return () => {
      clearInterval(again);
      toasts.dismiss(request.id);
    };
    // The request is a literal per story: show it once per mount.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [toasts]);
  return null;
}
