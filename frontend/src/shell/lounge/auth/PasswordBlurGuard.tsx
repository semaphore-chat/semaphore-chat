/**
 * Runs a field's rules when it is left. PasswordField has no onBlur of its own, so its screens wrap
 * it in this: focus moving to the field's own reveal button does not count as leaving it.
 */
import type { JSX, ReactNode } from 'react';

export interface PasswordBlurGuardProps {
  onLeave: () => void;
  children: ReactNode;
}

export function PasswordBlurGuard({ onLeave, children }: PasswordBlurGuardProps): JSX.Element {
  return (
    <div
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
          onLeave();
        }
      }}
    >
      {children}
    </div>
  );
}
