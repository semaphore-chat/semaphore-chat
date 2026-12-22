/**
 * The inbox (C4 I1a): `/direct-messages` and `/notifications`, registered at every width (`LOUNGE_ROUTES`). The
 * left island is the inbox's (`InboxLeft`: All / Messages / Mentions); `/notifications` is its Mentions tab, as
 * Discord's inbox has no notifications page. A phone shows the list; compact and wide show it beside a quiet centre
 * (Discord's Friends goes there, with I3). A conversation is its own screen (`DmConversationScreen`, I2b).
 *
 * The old deep link `/direct-messages?group=<id>[&highlight=…]` (a notification click, the OS notification, the
 * call bar's way back) is replaced by the conversation's own route, which both shells show (`legacyGroupRedirect`).
 * The centre is mounted at every width (hidden on a phone), so the redirect runs at all of them.
 */
import { useCallback, useEffect, useState, type JSX } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { Button, ChatPane, Icon, Stack, Text, useWidthRange } from '../../../kit';
import { legacyGroupRedirect } from '../../../data/inbox';
import { noteReplacing } from '../../routeMemory';
import { NewDmSheetConnected } from '../pieces/inbox/NewDmSheet';
import { FirstStep } from '../pieces/inbox/firstStep';
import { useFirstStep } from '../pieces/inbox/useFirstStep';
import type { ThreeIslandsScreen } from '../screen';

export function InboxHome(): JSX.Element | null {
  const { search } = useLocation();
  const navigate = useNavigate();
  const target = legacyGroupRedirect(search);
  const [composing, setComposing] = useState(false);
  const closeComposer = useCallback(() => setComposing(false), []);
  // A phone shows the list, not this centre: the list has the first step there.
  const firstStep = useFirstStep();
  const showFirstStep = useWidthRange() !== 'phone' && firstStep.show;

  useEffect(() => {
    if (target === null) return;
    noteReplacing();
    navigate(target, { replace: true });
  }, [target, navigate]);

  if (target !== null) return null;
  const newMessage = (
    <Button variant={showFirstStep ? 'ghost' : 'soft'} startIcon={<Icon name="Pencil" />} onClick={() => setComposing(true)}>
      New message
    </Button>
  );
  return (
    <ChatPane
      state={
        <Stack gap="xs" align="start">
          {showFirstStep ? (
            <FirstStep canCreate={firstStep.canCreate} as="h1">
              {newMessage}
            </FirstStep>
          ) : (
            <>
              <Text variant="title" as="h1">
                Your inbox
              </Text>
              <Text tone="secondary">Pick a conversation or a mention from the list.</Text>
              {newMessage}
            </>
          )}
          <NewDmSheetConnected open={composing} onClose={closeComposer} />
        </Stack>
      }
    />
  );
}

const useInboxTitle = () => 'Inbox';

const inboxScreen: ThreeIslandsScreen = {
  template: 'threeIslands',
  place: 'inbox',
  phonePane: 'left',
  Centre: InboxHome,
  right: null,
  useTitle: useInboxTitle,
};

/** `/notifications`: the same screen, its Mentions tab (the tab comes from the path). */
export const mentionsScreen: ThreeIslandsScreen = { ...inboxScreen, useTitle: () => 'Mentions' };

export default inboxScreen;
