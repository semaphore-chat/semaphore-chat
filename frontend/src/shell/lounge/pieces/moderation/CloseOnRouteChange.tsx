/**
 * Closes what is open for a person when the route changes under it (a notification, a deep link): it was opened in the
 * community and channel on screen then. Render it while the thing is open. Nothing without a router (stories).
 */
import { useEffect, useRef, type JSX } from 'react';
import { useInRouterContext, useLocation } from 'react-router-dom';

function Watch({ onChange }: { onChange(): void }): null {
  const { pathname } = useLocation();
  const openedAt = useRef(pathname);
  useEffect(() => {
    if (openedAt.current === pathname) return;
    openedAt.current = pathname;
    onChange();
  }, [pathname, onChange]);
  return null;
}

export function CloseOnRouteChange({ onChange }: { onChange(): void }): JSX.Element | null {
  return useInRouterContext() ? <Watch onChange={onChange} /> : null;
}
