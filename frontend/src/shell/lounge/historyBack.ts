/**
 * A screen's Back: a step back in the history when this app has an entry below the current one, else the fallback in
 * place of this one (a link opened on its own). The router's index in `history.state` decides: the path shown last
 * can be ahead of this entry (after the browser's Back), and stepping back from the first entry leaves the app.
 */
import { useCallback } from 'react';
import { useNavigate } from 'react-router-dom';

export function useHistoryBack(fallback: string): () => void {
  const navigate = useNavigate();
  return useCallback(() => {
    // Only the first entry is 0: the router numbers it on load. An entry with no number was made by a link or a
    // typed address within the page (the hash router leaves those unnumbered), so there is one below it.
    const index = (window.history.state as { idx?: number } | null)?.idx;
    if (index === 0) void navigate(fallback, { replace: true });
    else void navigate(-1);
  }, [fallback, navigate]);
}
