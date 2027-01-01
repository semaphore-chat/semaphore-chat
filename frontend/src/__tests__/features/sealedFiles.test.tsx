/** Files of encrypted messages in the chat: they are saved or shown from memory, never reached by an address. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, render, renderHook, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ReactNode } from 'react';
import { KitProvider } from '../../kit';
import { FileCacheProvider } from '../../contexts/AvatarCacheContext';
import { useAttachmentOpener } from '../../data/chat/useAttachmentOpener';
import { clearFiles, fileState, fileUrl, MAX_REFS, openFile, refOf, rememberFiles } from '../../e2ee/chat/files';
import { MessageMediaViewer } from '../../shell/lounge/screens/chat/MessageMediaViewer';
import { useAuthenticatedFile } from '../../hooks/useAuthenticatedFile';
import type { Message } from '../../types/message.type';
import { toAttachmentViews } from '../../data/chat/messageRowModel';
import { SealedAttachment } from '../../shell/lounge/screens/chat/SealedAttachment';
import { useVideoUrl } from '../../hooks/useVideoUrl';
import { ensureFileReachable } from '../../utils/fileDownload';
import { logger } from '../../utils/logger';
import * as words from '../../data/chat/encryptionWords';
import { png, storedFile, text, type Stored } from '../e2ee/chat/fileBytes';

const served = vi.hoisted(() => ({ fetch: vi.fn<(url: string, init?: RequestInit) => Promise<Response>>() }));
vi.mock('../../utils/authenticatedFetch', () => ({ fetchWithSession: served.fetch }));

const files = new Map<string, Stored['stored']>();
let open: ReturnType<typeof vi.spyOn>;
let plain: ReturnType<typeof vi.spyOn>;
let clicked: ReturnType<typeof vi.spyOn>;

beforeEach(() => {
  clearFiles();
  served.fetch.mockReset().mockImplementation(async (url) => new Response(files.get(url.split('/').pop()!)));
  URL.createObjectURL = vi.fn(() => 'blob:x');
  URL.revokeObjectURL = vi.fn();
  open = vi.spyOn(window, 'open').mockReturnValue(null);
  plain = vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response(null));
  clicked = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);
});
afterEach(() => vi.restoreAllMocks());

const addresses = () => [...served.fetch.mock.calls, ...plain.mock.calls].map((call) => String(call[0]));
const noSealedAddress = () => {
  expect(addresses().filter((url) => url.includes('sealed'))).toEqual([]);
  expect(open).not.toHaveBeenCalled();
  expect(document.querySelector('iframe, object, embed')).toBeNull();
};

async function view(content: Uint8Array, mime: string, more: object = {}) {
  const one = await storedFile(content, { mime, name: 'thing.png', ...more });
  files.set(one.ref.id, one.stored);
  return toAttachmentViews(rememberFiles('m', [one.ref]))[0];
}

const wrapper = ({ children }: { children: ReactNode }) => (
  <FileCacheProvider>
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      {children}
    </KitProvider>
  </FileCacheProvider>
);

function Tile({ file, onView = () => undefined }: { file: Awaited<ReturnType<typeof view>>; onView?: () => void }) {
  const opener = useAttachmentOpener();
  return <SealedAttachment file={file} row={{ current: null }} opener={opener} pointerFirst={false} onView={onView} />;
}

describe('a sealed id and the server’s addresses', () => {
  it.each(['text/html', 'image/png', 'image/svg+xml'])('%s is saved from memory, never opened in a tab', async (mime) => {
    const file = await view(png(1, 1), mime);
    const { result } = renderHook(() => useAttachmentOpener(), { wrapper });
    result.current.open({ id: file.id, name: file.name, mimeType: file.mimeType, size: file.size });
    await waitFor(() => expect(clicked).toHaveBeenCalled());
    expect((clicked.mock.contexts[0] as HTMLAnchorElement).getAttribute('href')).toBe('blob:x');
    noSealedAddress();
  });

  it('has no address, and is no file to what reads by id, as an avatar does', async () => {
    const file = await view(png(1, 1), 'image/png');
    await openFile(file.id, 'file');
    served.fetch.mockClear();
    const { result } = renderHook(
      () => ({ url: useVideoUrl(file.id), read: useAuthenticatedFile(file.id, { fetchBlob: true, fetchMetadata: true }) }),
      { wrapper },
    );
    expect(result.current.url).toBeNull();
    await expect(ensureFileReachable(file.id)).rejects.toThrow();
    await act(async () => undefined);
    expect(result.current.read).toMatchObject({ blobUrl: null, metadata: null, error: null });
    expect(served.fetch).not.toHaveBeenCalled();
    noSealedAddress();
  });
});

describe('the tile', () => {
  it('loads a small picture by itself and opens the viewer', async () => {
    const onView = vi.fn();
    render(<Tile file={await view(png(10, 10), 'image/png', { width: 10, height: 10 })} onView={onView} />, { wrapper });
    await waitFor(() => expect(document.querySelector('img')?.getAttribute('src')).toBe('blob:x'));
    await userEvent.click(screen.getByRole('button'));
    expect(onView).toHaveBeenCalled();
    noSealedAddress();
  });

  it('fetches any other file only when pressed', async () => {
    render(<Tile file={await view(text('<html>'), 'text/html')} onView={vi.fn()} />, { wrapper });
    expect(served.fetch).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole('button'));
    await waitFor(() => expect(clicked).toHaveBeenCalled());
    noSealedAddress();
  });

  it('asks for a large one, and says when what arrives is damaged', async () => {
    const file = await view(png(10, 10), 'image/png');
    render(<Tile file={{ ...file, size: 26 * 1024 * 1024 }} />, { wrapper });
    expect(served.fetch).not.toHaveBeenCalled();
    served.fetch.mockResolvedValue(new Response(new Uint8Array(3)));
    await userEvent.click(screen.getByRole('button', { name: new RegExp(words.TAP_TO_LOAD) }));
    const again = await screen.findByRole('button', { name: new RegExp(words.TRY_AGAIN) });
    expect(again).toHaveAccessibleName(expect.stringContaining(words.FILE_DAMAGED));
    expect(document.querySelector('img')).toBeNull();
  });

  it('shows a page called a picture as something to save', async () => {
    render(<Tile file={await view(text('<html>'), 'image/png')} onView={vi.fn()} />, { wrapper });
    const save = await screen.findByRole('button', { name: new RegExp(`thing.png.*${words.SAVE}`) });
    expect(document.querySelector('img')).toBeNull();
    await userEvent.click(save);
    await waitFor(() => expect(clicked).toHaveBeenCalled());
    noSealedAddress();
  });
});

const ID3 = new Uint8Array([...text('ID3'), 4, 0, 0]);
const MP4 = new Uint8Array([0, 0, 0, 24, ...text('ftypisom')]);
const player = () => document.querySelector<HTMLMediaElement>('audio, video');
const settle = () => act(async () => void (await new Promise((done) => setTimeout(done, 30))));

describe('coming back to a chat', () => {
  it.each([
    ['audio/mpeg', ID3],
    ['video/mp4', MP4],
  ])('%s starts nothing until it is pressed again', async (mime, content) => {
    const play = vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue(undefined);
    const file = await view(content, mime);
    const first = render(<Tile file={file} />, { wrapper });
    await userEvent.click(screen.getByRole('button'));
    await waitFor(() => expect(player()).not.toBeNull());
    first.unmount();
    play.mockClear();
    render(<Tile file={file} />, { wrapper });
    await settle();
    expect(player()).toBeNull();
    expect(play).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole('button', { name: /^Play/ }));
    await waitFor(() => expect(player()).not.toBeNull());
    expect(served.fetch).toHaveBeenCalledTimes(1);
  });
});

function Viewer({ message, fileId }: { message: Message; fileId: string }) {
  const opener = useAttachmentOpener();
  return <MessageMediaViewer request={{ message, fileId }} opener={opener} onDone={() => undefined} />;
}

const openRow = (file: Awaited<ReturnType<typeof view>>, more: Partial<Message> = {}) =>
  ({ id: 'm', attachments: [{ ...file, filename: file.name, fileType: 'IMAGE' }], sealedState: { state: 'open' }, ...more }) as unknown as Message;

describe('the viewer with a file of an encrypted message', () => {
  const shown = () => document.querySelector('img')?.getAttribute('src');

  it('draws it from memory and saves it from there', async () => {
    const file = await view(png(10, 10), 'image/png');
    render(<Viewer message={openRow(file)} fileId={file.id} />, { wrapper });
    await waitFor(() => expect(shown()).toBe('blob:x'));
    await userEvent.click(screen.getByRole('button', { name: /Download/ }));
    await waitFor(() => expect(clicked).toHaveBeenCalled());
    noSealedAddress();
  });

  it('asks for no address for a large one', async () => {
    const warned = vi.spyOn(logger, 'warn');
    const file = await view(png(10, 10), 'image/png');
    render(<Viewer message={openRow({ ...file, size: 26 * 1024 * 1024 })} fileId={file.id} />, { wrapper });
    await waitFor(() => expect(shown()).toBe('blob:x'));
    noSealedAddress();
    expect(addresses()).toHaveLength(1);
    // Nothing tried to reach it by an id either
    expect(warned).not.toHaveBeenCalled();
  });

  it('draws nothing that is no picture', async () => {
    const file = await view(text('<html>'), 'image/png');
    render(<Viewer message={openRow(file)} fileId={file.id} />, { wrapper });
    await waitFor(() => expect(fileState(file.id, 'file').status).toBe('ready'));
    expect(shown()).toBeUndefined();
  });

  it('holds what it draws', async () => {
    const file = await view(png(10, 10), 'image/png');
    render(<Viewer message={openRow(file)} fileId={file.id} />, { wrapper });
    await waitFor(() => expect(shown()).toBe('blob:x'));
    await crowdOut();
    expect(fileUrl(file.id, 'file')).not.toBeNull();
  });

  it('tries a network failure again when opened again', async () => {
    const file = await view(png(10, 10), 'image/png');
    served.fetch.mockRejectedValueOnce(new TypeError('offline'));
    const first = render(<Viewer message={openRow(file)} fileId={file.id} />, { wrapper });
    await waitFor(() => expect(fileState(file.id, 'file')).toEqual({ status: 'failed', why: 'network' }));
    await settle();
    expect(served.fetch).toHaveBeenCalledTimes(1);
    first.unmount();
    render(<Viewer message={openRow(file)} fileId={file.id} />, { wrapper });
    await waitFor(() => expect(shown()).toBe('blob:x'));
  });

  it('fetches a damaged file once, however often it is opened', async () => {
    const file = await view(png(10, 10), 'image/png');
    served.fetch.mockImplementation(async () => new Response(new Uint8Array(3)));
    const first = render(<Viewer message={openRow(file)} fileId={file.id} />, { wrapper });
    await waitFor(() => expect(fileState(file.id, 'file').status).toBe('failed'));
    first.unmount();
    render(<Viewer message={openRow(file)} fileId={file.id} />, { wrapper });
    await settle();
    expect(served.fetch).toHaveBeenCalledTimes(1);
  });
});

/** Opens more files than the cache keeps. */
async function crowdOut() {
  const one = await storedFile(png(1, 1));
  files.set(one.ref.id, one.stored);
  served.fetch.mockImplementation(async () => new Response(one.stored));
  const many = rememberFiles('crowd', Array.from({ length: 105 }, (_, n) => ({ ...one.ref, id: String(n) })));
  await act(async () => {
    for (const other of many) await openFile(other.id, 'file');
  });
}

describe('the row’s own button', () => {
  it('tries a network failure again', async () => {
    const file = await view(ID3, 'audio/mpeg');
    served.fetch.mockRejectedValueOnce(new TypeError('offline'));
    render(<Tile file={file} />, { wrapper });
    await userEvent.click(screen.getByRole('button'));
    await userEvent.click(await screen.findByRole('button', { name: new RegExp(words.TRY_AGAIN) }));
    await waitFor(() => expect(player()).not.toBeNull());
  });

  it('says a large file that is only saved will be saved, and saves it', async () => {
    const file = await view(text('notes'), 'text/plain');
    render(<Tile file={{ ...file, size: 26 * 1024 * 1024 }} />, { wrapper });
    const button = screen.getByRole('button', { name: new RegExp(`${words.SAVE}$`) });
    expect(button).not.toHaveAccessibleName(expect.stringContaining(words.TAP_TO_LOAD));
    await userEvent.click(button);
    await waitFor(() => expect(clicked).toHaveBeenCalled());
  });
});

describe('a ref that is not here', () => {
  it('is no failure: after a sign-out and a sign-in the file opens again', async () => {
    const one = await storedFile(png(10, 10));
    files.set(one.ref.id, one.stored);
    const file = toAttachmentViews(rememberFiles('m', [one.ref]))[0];
    const first = render(<Tile file={file} />, { wrapper });
    await waitFor(() => expect(document.querySelector('img')).not.toBeNull());
    await act(async () => clearFiles());
    expect(screen.queryByText(words.FILE_GONE)).toBeNull();
    first.unmount();
    rememberFiles('m', [one.ref]);
    render(<Tile file={file} />, { wrapper });
    await waitFor(() => expect(document.querySelector('img')).not.toBeNull());
  });

  it('is put back by the row that is shown, once the limit dropped it', async () => {
    const one = await storedFile(png(10, 10));
    files.set(one.ref.id, one.stored);
    const file = toAttachmentViews(rememberFiles('m', [one.ref]))[0];
    rememberFiles('other', Array.from({ length: MAX_REFS }, (_, n) => ({ ...one.ref, id: String(n) })));
    expect(refOf(file.id)).toBeUndefined();
    function Row() {
      const opener = useAttachmentOpener();
      const message = { id: 'm', sealedFiles: [one.ref] };
      return (
        <SealedAttachment file={file} message={message} row={{ current: null }} opener={opener} pointerFirst={false} onView={() => undefined} />
      );
    }
    render(<Row />, { wrapper });
    await waitFor(() => expect(document.querySelector('img')).not.toBeNull());
  });
});

describe('near the screen', () => {
  let report: (near: boolean) => void;
  beforeEach(() => {
    vi.stubGlobal(
      'IntersectionObserver',
      class {
        constructor(callback: (entries: { isIntersecting: boolean }[]) => void) {
          report = (near) => act(() => callback([{ isIntersecting: near }]));
        }
        observe() {}
        disconnect() {}
      },
    );
  });
  afterEach(() => vi.unstubAllGlobals());

  const ROW = { current: document.body };
  function Shown({ file }: { file: Awaited<ReturnType<typeof view>> }) {
    const opener = useAttachmentOpener();
    return <SealedAttachment file={file} row={ROW} opener={opener} pointerFirst={false} onView={() => undefined} />;
  }

  it('loads only there, and stops waiting once it leaves', async () => {
    const file = await view(png(10, 10), 'image/png');
    let signal: AbortSignal | undefined;
    served.fetch.mockImplementation((_url, init?: RequestInit) => {
      signal = init!.signal!;
      return new Promise(() => undefined);
    });
    render(<Shown file={file} />, { wrapper });
    await settle();
    expect(served.fetch).not.toHaveBeenCalled();
    report(true);
    await waitFor(() => expect(served.fetch).toHaveBeenCalledTimes(1));
    report(false);
    expect(signal?.aborted).toBe(true);
    await settle();
    expect(fileState(file.id, 'file')).toEqual({ status: 'idle' });
  });

  it('holds what it shows', async () => {
    const file = await view(png(10, 10), 'image/png');
    render(<Shown file={file} />, { wrapper });
    report(true);
    await waitFor(() => expect(fileUrl(file.id, 'file')).not.toBeNull());
    await crowdOut();
    expect(fileUrl(file.id, 'file')).not.toBeNull();
  });
});

describe('a save that waits', () => {
  it('is given up with the screen', async () => {
    const file = await view(text('notes'), 'text/plain');
    let signal: AbortSignal | undefined;
    served.fetch.mockImplementation((_url, init?: RequestInit) => {
      signal = init!.signal!;
      return new Promise(() => undefined);
    });
    const failed = vi.fn();
    const { result, unmount } = renderHook(() => useAttachmentOpener(failed), { wrapper });
    act(() => result.current.download({ id: file.id, name: file.name, mimeType: file.mimeType }));
    await waitFor(() => expect(served.fetch).toHaveBeenCalled());
    unmount();
    await settle();
    expect(signal?.aborted).toBe(true);
    expect(failed).not.toHaveBeenCalled();
  });
});
