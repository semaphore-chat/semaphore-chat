import { QueryClient } from '@tanstack/react-query';
import { clearSlowmode } from '../../data/slowmode';

export function createTestQueryClient(): QueryClient {
  clearSlowmode();
  return new QueryClient({
    defaultOptions: {
      queries: {
        retry: false,
        gcTime: Infinity,
      },
    },
  });
}
