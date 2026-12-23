/**
 * Replaces the current history entry with `to` (null: not yet): what an address with no page of its own does.
 *
 * The caller stays mounted until the page `to` leads to has loaded, because navigation is a transition. Its own
 * address can be asked for again meanwhile (the community clicked twice, the bookmark again), which unmounts nothing
 * and may not even render: the hash router hands out the same location for every link to one address. So it also
 * listens for that. Without it the address stays here, over an empty page, until a reload.
 */
import { useEffect } from 'react';
import { createPath, parsePath, useLocation, useNavigate } from 'react-router-dom';
import { noteReplacing } from '../routeMemory';

/** The path and query in the address bar, as the hash router reads them. */
function addressBarPath(): string {
  const { pathname = '/', search = '' } = parsePath(window.location.hash.slice(1));
  return createPath({ pathname, search });
}

export function useReplaceWith(to: string | null): void {
  const navigate = useNavigate();
  const { pathname, search, key } = useLocation();
  const here = createPath({ pathname, search });

  useEffect(() => {
    if (to === null || to === here) return;
    const replace = () => {
      // The entry is replaced: the next screen's Back must not think this one came before it.
      noteReplacing();
      void navigate(to, { replace: true });
    };
    replace();
    // The router hears the same event first (it listens from its own first commit on), so this has the last word.
    const onPopState = () => {
      if (addressBarPath() === here) replace();
    };
    window.addEventListener('popstate', onPopState);
    return () => window.removeEventListener('popstate', onPopState);
    // `key`: the app itself navigated here again.
  }, [to, here, key, navigate]);
}
