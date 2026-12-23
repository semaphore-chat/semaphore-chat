import type { JSX } from 'react';
import { Alert } from '../../../../kit';

/** A page of the list did not load: said over that edge of it, with a retry (`renderLoadFailed`). */
export function PageFailed({ title, onRetry }: { title: string; onRetry: () => void }): JSX.Element {
  return (
    <Alert severity="danger" oneLine action={{ label: 'Try again', onClick: onRetry }}>
      {title}
    </Alert>
  );
}

export const renderPageFailed = (edge: 'top' | 'bottom', retry: () => void): JSX.Element => (
  <PageFailed title={edge === 'top' ? "Couldn't load older messages" : "Couldn't load newer messages"} onRetry={retry} />
);
