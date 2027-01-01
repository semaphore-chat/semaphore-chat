/** The box above or instead of the composer, through the hook, on a fake device. */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../../../../msw/server';
import { useLocation } from 'react-router-dom';
import * as deviceWords from '../../../../../data/e2eeDeviceWords';
import { renderWithProviders } from '../../../../test-utils';
import { KitProvider } from '../../../../../kit';
import { E2eeSourceContext } from '../../../../../data/e2eeDevices';
import { useChatEncryption } from '../../../../../data/chat/useChatEncryption';
import * as words from '../../../../../data/chat/encryptionWords';
import { EncryptionBox, TurningNotice } from '../../../../../shell/lounge/screens/chat/EncryptionBox';
import { createFakeE2ee, e2eeChatView, e2eeRecovery, e2eeSnapshot, type FakeE2ee } from '../../../../../stories/fixtures/e2ee';

vi.mock('../../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const asked = { user: 'them', device: 'd', record: { number: 2, hash: 'drawn' } };
const onFailed = vi.fn();

function Screen() {
  const encryption = useChatEncryption({ chat: 'c', other: 'them', me: 'me', kind: { isGroup: false, others: 1 }, onFailed });
  return encryption.box.kind === 'none' ? (
    <>
      <TurningNotice encryption={encryption} />
      <p>the composer</p>
    </>
  ) : (
    <EncryptionBox encryption={encryption} me="me" name="Anna" />
  );
}

function Where() {
  return <output data-testid="where">{useLocation().pathname}</output>;
}

const show = (source: FakeE2ee) =>
  renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <E2eeSourceContext.Provider value={source}>
        <Screen />
        <Where />
      </E2eeSourceContext.Provider>
    </KitProvider>,
    { withTheme: false },
  );

const askedSource = (answer: 'stale' | 'none') =>
  createFakeE2ee(e2eeSnapshot({ chats: { c: e2eeChatView({ mode: 'asked', asked }) } }), { answer: { type: answer } });

// What "Start over?" reads when it opens
beforeEach(() => {
  server.use(
    http.get('http://localhost:3000/api/auth/methods', () =>
      HttpResponse.json({ hasPassword: true, passwordSignIn: true, provider: null }),
    ),
    http.get('http://localhost:3000/api/instance/settings/public', () => HttpResponse.json({ oidc: null })),
  );
});

describe('the box of an encrypted chat', () => {
  it('asks after the other side turned it off, with the record that was drawn', async () => {
    const source = askedSource('none');
    const { user } = show(source);
    expect(screen.getByText('Anna turned encryption off')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: words.WRITE_WITHOUT }));
    expect(source.taps).toContainEqual(['writeReadable', 'c', 'them', asked.record]);
    expect(await screen.findByText('the composer')).toBeInTheDocument();
  });

  it('turns it back on', async () => {
    const source = askedSource('none');
    const { user } = show(source);
    await user.click(screen.getByRole('button', { name: words.TURN_BACK_ON }));
    expect(source.taps).toContainEqual(['turn', 'c', 'them', true]);
  });

  it('stays closed when the answer is that the chat moved on', async () => {
    const source = askedSource('stale');
    const { user } = show(source);
    await user.click(screen.getByRole('button', { name: words.WRITE_WITHOUT }));
    expect(screen.queryByText('the composer')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: words.WRITE_WITHOUT })).toBeInTheDocument();
    expect(onFailed).toHaveBeenCalledWith(words.CHANGED_MEANWHILE);
  });

  it('says that the chat moved on where the other person is not the one shown', async () => {
    const source = createFakeE2ee(e2eeSnapshot({ chats: { c: e2eeChatView({ mode: 'asked', asked }) } }), {
      answer: { type: 'other_person' },
    });
    onFailed.mockClear();
    const { user } = show(source);
    await user.click(screen.getByRole('button', { name: words.TURN_BACK_ON }));
    expect(onFailed).toHaveBeenCalledWith(words.CHANGED_MEANWHILE);
  });

  it('shows the turning notice in the question’s place once it was answered with "on"', async () => {
    const source = createFakeE2ee(
      e2eeSnapshot({ chats: { c: e2eeChatView({ mode: 'asked', asked, turning: 'on' }) } }),
    );
    const { user } = show(source);
    expect(screen.getByText(words.TURNING_ON)).toBeInTheDocument();
    expect(screen.queryByText(words.STOPPED_SENDING)).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: words.WRITE_WITHOUT })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: words.CANCEL }));
    expect(source.taps).toContainEqual(['cancelTurn', 'c', 'them']);
  });

  it.each([
    [words.SEE_DEVICES, '/settings/sessions'],
    [deviceWords.START_OVER, '/'],
  ])('"It wasn\'t me" says to look through the devices first: %s', async (press, path) => {
    const source = createFakeE2ee(
      e2eeSnapshot({ phase: 'stopped', why: 'started_over', chats: { c: e2eeChatView({ mode: 'encrypted' }) } }),
    );
    const { user } = show(source);
    await user.click(screen.getByRole('button', { name: words.NOT_ME }));
    expect(screen.getByText(words.NOT_ME_BODY)).toBeInTheDocument();
    expect(source.taps.map(([name]) => name)).not.toContain('startOver');
    await user.click(screen.getByRole('button', { name: press }));
    expect(screen.getByTestId('where')).toHaveTextContent(path);
    expect(source.taps.some(([name]) => name === 'startOver')).toBe(press === deviceWords.START_OVER);
  });

  it('finishing setup: writes with no record', async () => {
    const source = createFakeE2ee(e2eeSnapshot({ phase: 'waiting', finishingUnknown: true }));
    const { user } = show(source);
    expect(screen.getByText(words.FINISHING)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: words.WRITE_WITHOUT }));
    expect(source.taps).toContainEqual(['writeReadable', 'c', 'them', null]);
  });

  it('a browser without an engine keeps the choice itself, and shows the composer then', async () => {
    const source = createFakeE2ee(e2eeSnapshot({ phase: 'unreadable', why: 'damaged' }), { noEngine: 'finishing_setup' });
    const { user } = show(source);
    await user.click(await screen.findByRole('button', { name: words.WRITE_WITHOUT }));
    expect(source.taps).toContainEqual(['allowWithoutEngine', 'me', 'c']);
    expect(await screen.findByText('the composer')).toBeInTheDocument();
  });

  it('offers no readable write where the chat is known to be encrypted', async () => {
    const source = createFakeE2ee(e2eeSnapshot({ phase: 'unreadable', why: 'damaged' }), {
      noEngine: 'no_keys',
      encryptedRecords: true,
    });
    show(source);
    expect(await screen.findByText(words.NO_KEYS)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: words.WRITE_WITHOUT })).not.toBeInTheDocument();
  });

  it('says that it is being turned on, with the way to call it off', async () => {
    const source = createFakeE2ee(e2eeSnapshot({ chats: { c: e2eeChatView({ turning: 'on' }) } }));
    const { user } = show(source);
    expect(screen.getByText(words.TURNING_ON)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: words.CANCEL }));
    expect(source.taps).toContainEqual(['cancelTurn', 'c', 'them']);
  });

  it('takes the server’s devices only after the warning, and sends what was shown', async () => {
    const offer = { user: 'me', head: null, claims: [], claims_over: true, offered: null };
    const source = createFakeE2ee(
      e2eeSnapshot({
        phase: 'stopped',
        why: 'forked',
        chats: { c: e2eeChatView({ mode: 'encrypted', offers: [offer] as never }) },
      }),
    );
    const { user } = show(source);
    await user.click(screen.getByRole('button', { name: words.USE_SERVER_DEVICES }));
    expect(source.taps.map(([name]) => name)).not.toContain('useDevices');
    expect(screen.getByText(words.useDevicesWarning(null))).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: words.USE_THEM }));
    expect(source.taps).toContainEqual(['useDevices', offer]);
  });

  it('waits for a yes with the way to start over', () => {
    show(createFakeE2ee(e2eeSnapshot({ phase: 'waiting', chats: { c: e2eeChatView({ mode: 'encrypted' }) } })));
    expect(screen.getByText(words.WAITING_TITLE)).toBeInTheDocument();
    expect(screen.getByText(words.WAITING_BOX)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: "I don't have my other devices" })).toBeInTheDocument();
  });

  it('after my own start over elsewhere: "That was me"', async () => {
    const source = createFakeE2ee(
      e2eeSnapshot({ phase: 'stopped', why: 'started_over', chats: { c: e2eeChatView({ mode: 'encrypted' }) } }),
    );
    const { user } = show(source);
    await user.click(screen.getByRole('button', { name: words.THAT_WAS_ME }));
    expect(source.taps).toContainEqual(['thatWasMe']);
  });
});

describe('starting over from a chat', () => {
  it('names the apps when a recovery key is on the list', async () => {
    const source = createFakeE2ee(
      e2eeSnapshot({
        phase: 'waiting',
        devices: [e2eeRecovery('r1')],
        chats: { c: e2eeChatView({ mode: 'encrypted' }) },
      }),
    );
    const { user } = show(source);
    await user.click(screen.getByRole('button', { name: deviceWords.NO_DEVICES }));
    expect(await screen.findByText(deviceWords.USE_RECOVERY_KEY_IN_APPS)).toBeInTheDocument();
  });
});
