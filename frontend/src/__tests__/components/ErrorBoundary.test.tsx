/**
 * ErrorBoundary's onError hook: told once about the error it caught, so callers can recover (the
 * auth route reloads its lazily loaded screen) without running side effects in the fallback's render.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import { ErrorBoundary } from '../../components/ErrorBoundary';

function Bomb(): never {
  throw new Error('Boom');
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('ErrorBoundary onError', () => {
  it('calls onError with the caught error and shows the fallback', () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    const onError = vi.fn();

    render(
      <ErrorBoundary onError={onError} fallback={<div>fallback</div>}>
        <Bomb />
      </ErrorBoundary>,
    );

    expect(screen.getByText('fallback')).toBeInTheDocument();
    expect(onError).toHaveBeenCalledTimes(1);
    expect(onError).toHaveBeenCalledWith(expect.objectContaining({ message: 'Boom' }));
  });
});
