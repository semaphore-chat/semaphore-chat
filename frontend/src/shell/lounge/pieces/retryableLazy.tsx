/**
 * A lazy piece of a screen whose chunk may fail to load (offline, or gone after a deploy): it fails on its own,
 * with `failed` in its place and the rest of the shell left as it was. `lazy` keeps a rejection for good, so
 * `retry` asks for the chunk again with a new one.
 */
import { lazy, Suspense, useState, type ComponentType, type JSX, type ReactNode } from 'react';
import { ScreenBoundary } from '../frame/ScreenBoundary';

export interface RetryableProps<P> {
  /** A change clears a failure. */
  resetKey: string;
  /** While the chunk loads. */
  pending: ReactNode;
  failed(retry: () => void): ReactNode;
  props: P;
}

export function retryableLazy<P extends object>(load: () => Promise<{ default: ComponentType<P> }>) {
  let Piece = lazy(load);
  return function RetryableLazy({ resetKey, pending, failed, props }: RetryableProps<P>): JSX.Element {
    const [, setTries] = useState(0);
    const Current = Piece as ComponentType<P>;
    return (
      <ScreenBoundary
        resetKey={resetKey}
        fallback={(reset) =>
          failed(() => {
            Piece = lazy(load);
            setTries((tries) => tries + 1);
            reset();
          })
        }
      >
        <Suspense fallback={pending}>
          <Current {...props} />
        </Suspense>
      </ScreenBoundary>
    );
  };
}
