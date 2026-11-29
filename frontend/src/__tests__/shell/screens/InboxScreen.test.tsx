/**
 * The inbox screen (C4 I1a): its quiet centre, and the old `?group=` deep link replaced by the conversation's own
 * route (which the old shell shows until I2b).
 */
import { describe, expect, it } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import { useLocation } from 'react-router-dom';
import { KitProvider } from '../../../kit';
import inboxScreen, { InboxHome, mentionsScreen } from '../../../shell/lounge/screens/InboxScreen';
import { renderWithProviders } from '../../test-utils';

function Where() {
  const { pathname, search } = useLocation();
  return <output data-testid="where">{`${pathname}${search}`}</output>;
}

function setup(entry: string) {
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <InboxHome />
      <Where />
    </KitProvider>,
    { routerProps: { initialEntries: [entry] } },
  );
}

const where = () => screen.getByTestId('where').textContent;

describe('InboxScreen', () => {
  it('the centre says to pick from the list', () => {
    setup('/direct-messages');
    expect(screen.getByRole('heading', { level: 1, name: 'Your inbox' })).toBeInTheDocument();
    expect(where()).toBe('/direct-messages');
  });

  it('the centre has a New message button that opens the picker', async () => {
    const { user } = setup('/direct-messages');
    await user.click(screen.getByRole('button', { name: 'New message' }));
    expect(await screen.findByRole('dialog', { name: 'New message' })).toBeInTheDocument();
  });

  it('?group= (a notification, the call bar) opens the conversation route, with its highlight', async () => {
    setup('/direct-messages?group=dm-7&highlight=msg-3');
    await waitFor(() => expect(where()).toBe('/direct-messages/dm-7?highlight=msg-3'));
  });

  it('the inbox and its Mentions tab: the inbox left island, the list on a phone, no right island', () => {
    for (const screenDescriptor of [inboxScreen, mentionsScreen]) {
      expect(screenDescriptor).toMatchObject({ template: 'threeIslands', place: 'inbox', phonePane: 'left', right: null });
    }
  });
});
