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
    const index = (window.history.state as { idx?: number } | null)?.idx ?? 0;
    if (index > 0) void navigate(-1);
    else void navigate(fallback, { replace: true });
  }, [fallback, navigate]);
}
