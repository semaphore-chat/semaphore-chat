import { useCallback } from 'react';
import { useNavigate } from 'react-router-dom';
import { useWidthRange } from '../../kit';
import { previousPathname } from '../routeMemory';
import { useLoungeLinks } from './links';

const pathOf = (href: string) => href.replace(/^#/, '');

/**
 * Back (B6): to the community's home. When the screen before this one was that home, it is a step back in the
 * history (its scroll and the channel row's focus come back); a cold deep link replaces this entry instead.
 * (The app's hash history keeps no index in history.state, so the frame's own record of the Lounge path shown
 * before this one decides; it is cleared whenever a page without the shell shows in between.) `goHome` always replaces.
 */
export function useCommunityBack(communityId: string): { onBack: (() => void) | undefined; goHome: () => void } {
  const navigate = useNavigate();
  // Back is a phone's: at compact and wide the community's list is on screen beside the screen.
  const phone = useWidthRange() === 'phone';
  const homePath = pathOf(useLoungeLinks().community(communityId));
  const onBack = useCallback(() => {
    if (previousPathname() === homePath) navigate(-1);
    else navigate(homePath, { replace: true });
  }, [homePath, navigate]);
  const goHome = useCallback(() => navigate(homePath, { replace: true }), [homePath, navigate]);
  return { onBack: phone ? onBack : undefined, goHome };
}
