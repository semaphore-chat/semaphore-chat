import { describe, it, expect } from 'vitest';
import { QueryClient } from '@tanstack/react-query';
import { channelsControllerFindOneQueryKey } from '../../api-client/@tanstack/react-query.gen';
import { byMutation, byOperation } from '../../utils/operationKey';

describe('byOperation', () => {
  it('matches the generated keys of its operation, narrowed by path', () => {
    const queryClient = new QueryClient();
    const key = channelsControllerFindOneQueryKey({ path: { id: 'a' } });
    queryClient.setQueryData(key, {} as never);
    const found = (filter: ReturnType<typeof byOperation>) =>
      queryClient.getQueryCache().findAll({ queryKey: filter }).length;

    expect(found(byOperation('channelsControllerFindOne'))).toBe(1);
    expect(found(byOperation('channelsControllerFindOne', { path: { id: 'a' } }))).toBe(1);
    expect(found(byOperation('channelsControllerFindOne', { path: { id: 'b' } }))).toBe(0);
    expect(found(byOperation('channelsControllerGetMentionableChannels'))).toBe(0);
  });

  it('only takes operations the generated client has', () => {
    // @ts-expect-error no such operation
    byOperation('channelsControllerNoSuchOperation');
    // @ts-expect-error a mutation has no query
    byOperation('userControllerSetUserPassword');
    // @ts-expect-error a query is not a mutation
    byMutation('channelsControllerFindOne');
  });
});
