/**
 * Tells utils/activeContextTracking which conversation the router shows. Mounted once, by the app shell, above
 * both designs.
 */
import { useLayoutEffect } from 'react';
import { matchPath, useLocation } from 'react-router-dom';
import { readThreadParam } from '../data/chat/threadParam';
import { NOTHING_VIEWED, setViewedConversation } from '../utils/activeContextTracking';
import { useShellWidthRange } from './widthRange';

export function useTrackViewedConversation(): void {
  const { pathname, search } = useLocation();
  const narrow = useShellWidthRange() !== 'wide';

  const channelId = matchPath('/community/:communityId/channel/:channelId', pathname)?.params.channelId ?? null;
  const directMessageGroupId = matchPath('/direct-messages/:dmGroupId', pathname)?.params.dmGroupId ?? null;
  const threadId = readThreadParam(new URLSearchParams(search));
  const threadCovers = threadId !== null && narrow;

  useLayoutEffect(() => {
    setViewedConversation({ channelId, directMessageGroupId, threadId, threadCovers });
    return () => setViewedConversation(NOTHING_VIEWED);
  }, [channelId, directMessageGroupId, threadId, threadCovers]);
}
