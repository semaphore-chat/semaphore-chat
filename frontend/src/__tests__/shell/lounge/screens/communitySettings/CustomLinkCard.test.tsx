/**
 * The custom link card (shell/lounge/screens/communitySettings/CustomLinkCard.tsx): each state of the card, the set and
 * change dialog's words and refusals, and turning the link off.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { delay, http, HttpResponse } from 'msw';
import { server } from '../../../../msw/server';
import { renderWithProviders } from '../../../../test-utils';
import { KitProvider } from '../../../../../kit';
import { CustomLinkCard } from '../../../../../shell/lounge/screens/communitySettings/CustomLinkCard';
import { copyToClipboard } from '../../../../../utils/clipboard';

const BASE_URL = 'http://localhost:3000';
const URL = `${BASE_URL}/api/invite/custom/:communityId`;

vi.mock('../../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

vi.mock('../../../../../utils/clipboard', () => ({ copyToClipboard: vi.fn() }));

const link = (name: string | null, uses = 0) => ({ communityId: 'c-1', name, uses, allowsSignUp: false });
const answer = (name: string | null, uses = 0) => http.get(URL, () => HttpResponse.json(link(name, uses)));
const settings = (registrationMode: string, extra: Record<string, unknown> = {}) =>
  http.get(`${BASE_URL}/api/instance/settings/public`, () => HttpResponse.json({ name: 'Couch', registrationMode, oidc: null, ...extra }));
const refused = (status: number, errorCode?: string) =>
  HttpResponse.json({ statusCode: status, errorCode, message: 'Refused' }, { status });

function renderCard(canEdit = true) {
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <CustomLinkCard communityId="c-1" canEdit={canEdit} />
    </KitProvider>,
  );
}

const INVITE_ONLY_NOTE =
  'Anyone with an account on this server who knows or guesses this link can join this community. People without an account still need an invite link.';
const shows = (text: string) => (_: string, element: Element | null) => element?.textContent === text && element.tagName === 'SPAN' && !element.firstElementChild;

beforeEach(() => {
  vi.mocked(copyToClipboard).mockReset().mockResolvedValue(undefined);
  server.use(settings('INVITE_ONLY'), answer(null));
});

describe('the card', () => {
  it('shows one loading line', () => {
    server.use(http.get(URL, async () => delay('infinite')));
    renderCard();
    expect(screen.getByRole('status', { name: 'Loading the custom link' })).toBeInTheDocument();
  });

  it('that failed to load tries again', async () => {
    let calls = 0;
    server.use(http.get(URL, () => (calls++ === 0 ? refused(500) : HttpResponse.json(link('couch', 1)))));
    const { user } = renderCard();

    expect(await screen.findByText("Couldn't load the custom link.")).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('1 joined with this link')).toBeInTheDocument();
  });

  it('off, offers to set one to who may edit', async () => {
    renderCard();
    expect(await screen.findByRole('button', { name: 'Set a custom link' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Custom link' })).toBeInTheDocument();
    expect(screen.getByText(INVITE_ONLY_NOTE)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Copy link' })).toBeNull();
  });

  it('off, is not there for who may only invite', async () => {
    const { queryClient } = renderCard(false);
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    await waitFor(() => expect(screen.queryByRole('status', { name: 'Loading the custom link' })).toBeNull());
    expect(screen.queryByText('Custom link')).toBeNull();
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('on, shows the link and count, and copies it', async () => {
    server.use(answer('couch', 1204));
    const { user } = renderCard();

    expect(await screen.findByText(shows(`${window.location.origin}/#/join/couch`))).toBeInTheDocument();
    expect(screen.getByText('1,204 joined with this link')).toBeInTheDocument();
    for (const name of ['Change', 'Turn off']) expect(screen.getByRole('button', { name })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Copy link' }));
    expect(copyToClipboard).toHaveBeenCalledWith(expect.stringMatching(/\/#\/join\/couch$/));
    expect(await screen.findByText('Invite link copied')).toBeInTheDocument();
  });

  it('on, gives who may only invite Copy link alone', async () => {
    server.use(answer('couch', 0));
    renderCard(false);

    expect(await screen.findByText('0 joined with this link')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Copy link' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Change' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Turn off' })).toBeNull();
  });

  it.each([
    ['OPEN', 'Anyone who knows or guesses this link can join this community, including people new to this server.'],
    ['CLOSED', "Anyone with an account on this server who knows or guesses this link can join this community. This server isn't taking new accounts."],
  ])('says who the link lets in on a %s server', async (mode, note) => {
    server.use(settings(mode), http.get(URL, () => HttpResponse.json({ ...link('couch'), allowsSignUp: mode === 'OPEN' })));
    renderCard();
    expect(await screen.findByText(note)).toBeInTheDocument();
  });

  it.each(['CLOSED', 'INVITE_ONLY'])('with a sign-in provider on a %s server says whoever can sign in', async (mode) => {
    server.use(settings(mode, { oidc: { buttonText: 'Sign in with Company', startUrl: '/api/auth/oidc/start' } }));
    renderCard();
    expect(
      await screen.findByText('Anyone who can sign in to this server and knows or guesses this link can join this community.'),
    ).toBeInTheDocument();
  });

  it('says no more than it knows when the server settings do not load', async () => {
    server.use(http.get(`${BASE_URL}/api/instance/settings/public`, () => refused(500)));
    renderCard();
    expect(
      await screen.findByText('Anyone with an account on this server who knows or guesses this link can join this community.'),
    ).toBeInTheDocument();
  });
});

describe('setting and changing', () => {
  async function openSet() {
    const view = renderCard();
    await view.user.click(await screen.findByRole('button', { name: 'Set a custom link' }));
    const dialog = within(screen.getByRole('dialog', { name: 'Set a custom link' }));
    return { ...view, dialog, field: dialog.getByRole('textbox', { name: 'Link name' }), save: dialog.getByRole('button', { name: 'Save link' }) };
  }

  it('keeps the cursor in place when a capital is typed in the middle', async () => {
    server.use(answer('old-name', 1));
    const { user } = renderCard();
    await user.click(await screen.findByRole('button', { name: 'Change' }));
    const field = screen.getByRole<HTMLInputElement>('textbox', { name: 'Link name' });
    await user.type(field, 'BIG-', { initialSelectionStart: 4, initialSelectionEnd: 4 });
    expect(field).toHaveValue('old-big-name');
  });

  it('closes when the right to edit goes', async () => {
    server.use(answer('old-name', 1));
    const card = (canEdit: boolean) => (
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <CustomLinkCard communityId="c-1" canEdit={canEdit} />
      </KitProvider>
    );
    const { user, rerender } = renderWithProviders(card(true));
    await user.click(await screen.findByRole('button', { name: 'Change' }));
    rerender(card(false));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('lower-cases as you type, shows the link to be, saves it', async () => {
    const bodies: unknown[] = [];
    server.use(
      http.put(URL, async ({ request }) => {
        bodies.push(await request.json());
        server.use(answer('our-club'));
        return HttpResponse.json(link('our-club'));
      }),
    );
    const { user, dialog, field, save } = await openSet();

    expect(save).toBeDisabled();
    expect(field).toHaveFocus();
    expect(field).toHaveAttribute('placeholder', 'our-name');
    expect(dialog.getByText('3 to 32 characters: letters, numbers and hyphens.')).toBeInTheDocument();
    expect(dialog.getByText(shows(`${window.location.origin}/#/join/our-name`))).toBeInTheDocument();
    await user.type(field, 'Our-Club');
    expect(field).toHaveValue('our-club');
    expect(dialog.getByText(shows(`${window.location.origin}/#/join/our-club`))).toBeInTheDocument();
    expect(dialog.queryByText(/stops working at once/)).toBeNull();
    await user.click(save);

    expect(await screen.findByText('Custom link saved')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(bodies).toEqual([{ name: 'our-club' }]);
    expect(await screen.findByRole('button', { name: 'Copy link' })).toBeInTheDocument();
  });

  it.each([
    ['ab', 'Use at least 3 characters.'],
    ['a'.repeat(33), 'Use 32 characters or fewer.'],
    ['our_name', 'Use only letters, numbers and hyphens.'],
    ['-our', 'Start and end with a letter or number, and use one hyphen at a time.'],
  ])('refuses %s only once Save link is pressed, then as you type', async (name, message) => {
    const { user, dialog, field, save } = await openSet();

    await user.type(field, name);
    expect(dialog.queryByText(message)).toBeNull();
    await user.click(save);
    expect(dialog.getByText(message)).toBeInTheDocument();
    await user.clear(field);
    await user.type(field, 'fine');
    expect(dialog.queryByText(message)).toBeNull();
  });

  it('puts a taken name on the field and stays open', async () => {
    server.use(http.put(URL, () => refused(409, 'CUSTOM_LINK_TAKEN')));
    const { user, dialog, field, save } = await openSet();

    await user.type(field, 'gaming');
    await user.click(save);
    expect(await dialog.findByText('That name is taken. Try another.')).toBeInTheDocument();
    expect(field).toHaveAttribute('aria-invalid', 'true');
    await user.type(field, 's');
    expect(dialog.queryByText('That name is taken. Try another.')).toBeNull();
  });

  it('holds both buttons while saving, and sends one request', async () => {
    let calls = 0;
    server.use(
      http.put(URL, async () => {
        calls++;
        return delay('infinite');
      }),
    );
    const { user, dialog, field } = await openSet();

    await user.type(field, 'gaming{Enter}{Enter}');
    await waitFor(() => expect(dialog.getByRole('button', { name: 'Cancel' })).toBeDisabled());
    expect(dialog.getByRole('button', { name: /Save link/ })).toHaveAttribute('aria-busy', 'true');
    expect(calls).toBe(1);
  });

  it('keeps the dialog open with an alert on any other failure', async () => {
    server.use(http.put(URL, () => refused(500)));
    const { user, dialog, field, save } = await openSet();

    await user.type(field, 'gaming');
    await user.click(save);
    expect(await dialog.findByRole('alert')).toHaveTextContent("Couldn't save the link. Try again.");
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });

  it('changing warns about the old name and waits for a change', async () => {
    server.use(answer('old-name', 3));
    const { user } = renderCard();
    await user.click(await screen.findByRole('button', { name: 'Change' }));
    const dialog = within(screen.getByRole('dialog', { name: 'Change the custom link' }));

    expect(dialog.getByRole('textbox', { name: 'Link name' })).toHaveValue('old-name');
    expect(dialog.getByText('“old-name” stops working at once, and another community can take it.')).toBeInTheDocument();
    expect(dialog.getByRole('button', { name: 'Save link' })).toBeDisabled();
    await user.type(dialog.getByRole('textbox', { name: 'Link name' }), '2');
    expect(dialog.getByRole('button', { name: 'Save link' })).toBeEnabled();
  });
});

describe('turning off', () => {
  async function ask() {
    server.use(answer('couch', 2));
    const view = renderCard();
    await view.user.click(await screen.findByRole('button', { name: 'Turn off' }));
    const dialog = within(screen.getByRole('dialog', { name: 'Turn off the custom link?' }));
    expect(
      dialog.getByText('“couch” stops working at once, and another community can take the name. People who joined with it stay.'),
    ).toBeInTheDocument();
    return { ...view, dialog };
  }

  it('turns the link off', async () => {
    server.use(http.delete(URL, () => new HttpResponse(null, { status: 204 })));
    const { user, dialog } = await ask();
    server.use(answer(null));
    await user.click(dialog.getByRole('button', { name: 'Turn off link' }));

    expect(await screen.findByText('Custom link turned off')).toBeInTheDocument();
    expect(await screen.findByRole('button', { name: 'Set a custom link' })).toBeInTheDocument();
  });

  it('says when it could not', async () => {
    server.use(http.delete(URL, () => refused(500)));
    const { user, dialog } = await ask();
    await user.click(dialog.getByRole('button', { name: 'Turn off link' }));

    expect(await screen.findByText("Couldn't turn off the link. Try again.")).toBeInTheDocument();
  });
});
