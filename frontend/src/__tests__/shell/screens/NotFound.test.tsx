/**
 * The Lounge's not-found page (the old router's `*`, #848 C4): the message and the way back to the inbox.
 */
import { describe, expect, it } from 'vitest';
import { screen } from '@testing-library/react';
import { Route, Routes, useLocation } from 'react-router-dom';
import { KitProvider } from '../../../kit';
import { NotFoundBody } from '../../../shell/lounge/screens/NotFoundScreen';
import { renderWithProviders } from '../../test-utils';

function Where(): React.JSX.Element {
  return <p data-testid="where">{useLocation().pathname}</p>;
}

function renderNotFound() {
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <Routes>
        <Route path="*" element={<NotFoundBody />} />
      </Routes>
      <Where />
    </KitProvider>,
    { routerProps: { initialEntries: ['/no/such/page'] } },
  );
}

describe('The not-found page', () => {
  it('says the page is not there and offers the inbox', async () => {
    const view = renderNotFound();
    expect(screen.getByRole('heading', { name: 'Page not found' })).toBeInTheDocument();
    expect(screen.getByText(/This page doesn't exist/)).toBeInTheDocument();
    await view.user.click(screen.getByRole('button', { name: 'Go to inbox' }));
    expect(screen.getByTestId('where')).toHaveTextContent('/direct-messages');
  });
});
