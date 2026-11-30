/**
 * The inbox (C4 I1a): `/direct-messages` and `/notifications`, registered at every width (`LOUNGE_ROUTES`). The
 * left island is the inbox's (`InboxLeft`: All / Messages / Mentions); `/notifications` is its Mentions tab, as
 * Discord's inbox has no notifications page. A phone shows the list; compact and wide show it beside a quiet centre
 * (Discord's Friends goes there, with I3). A conversation opens the old shell's route until I2b converts it.
 *
 * The old deep link `/direct-messages?group=<id>[&highlight=…]` (a notification click, the OS notification, the
 * call bar's way back) is replaced by the conversation's own route, which the old shell shows (`legacyGroupRedirect`;
 * I2b removes it). The centre is mounted at every width (hidden on a phone), so the redirect runs at all of them.
 */
import { useCallback, useEffect, useState, type JSX } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { Button, ChatPane, Icon, Stack, Text } from '../../../kit';
import { legacyGroupRedirect } from '../../../data/inbox';
import { noteReplacing } from '../../routeMemory';
import { NewDmSheetConnected } from '../pieces/inbox/NewDmSheet';
import type { ThreeIslandsScreen } from '../screen';

export function InboxHome(): JSX.Element | null {
  const { search } = useLocation();
  const navigate = useNavigate();
  const target = legacyGroupRedirect(search);
  const [composing, setComposing] = useState(false);
  const closeComposer = useCallback(() => setComposing(false), []);

  useEffect(() => {
    if (target === null) return;
    noteReplacing();
    navigate(target, { replace: true });
  }, [target, navigate]);

  if (target !== null) return null;
  return (
    <ChatPane
      state={
        <Stack gap="xs" align="start">
          <Text variant="title" as="h1">
            Your inbox
          </Text>
          <Text tone="secondary">Pick a conversation or a mention from the list.</Text>
          <Button variant="soft" startIcon={<Icon name="Pencil" />} onClick={() => setComposing(true)}>
            New message
          </Button>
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
