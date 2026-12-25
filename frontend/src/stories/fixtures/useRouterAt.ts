import { useEffect, useState } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';

/**
 * Puts the story's router on `path`, and says when it is there: render the frame then. The router moves in a
 * transition, which on a busy machine commits seconds after a plain `setState` beside it. A frame shown before that
 * would see a second navigation, and RouteFocus would move focus off whatever a test had focused by then.
 * Once there it stays true: the story's own links may lead elsewhere.
 */
export function useRouterAt(path: string): boolean {
  const navigate = useNavigate();
  const { pathname, search } = useLocation();
  const here = `${pathname}${search}` === path;
  const [arrived, setArrived] = useState(false);
  // An effect, not a layout effect: react-router ignores a navigate() before its own effects have run.
  useEffect(() => {
    if (arrived) return;
    if (here) setArrived(true);
    else navigate(path, { replace: true });
  }, [arrived, here, navigate, path]);
  return arrived;
}
