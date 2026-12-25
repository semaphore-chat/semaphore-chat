import { useState } from 'react';

/** Forgets what an earlier story left in this tab, before the screen reads it. */
export function CleanTab({ seed, children }: { seed?: () => void; children: React.ReactNode }) {
  useState(() => {
    sessionStorage.clear();
    seed?.();
  });
  return <>{children}</>;
}
