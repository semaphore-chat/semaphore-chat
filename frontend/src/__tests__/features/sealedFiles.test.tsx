/** Files of encrypted messages in the chat: they are saved or shown from memory, never reached by an address. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { render, renderHook, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ReactNode } from 'react';
import { KitProvider } from '../../kit';
import { FileCacheProvider, useFileCache } from '../../contexts/AvatarCacheContext';
import { useAttachmentOpener } from '../../data/chat/useAttachmentOpener';
import { clearFiles, rememberFiles } from '../../e2ee/chat/files';
import { toAttachmentViews } from '../../data/chat/messageRowModel';
import { SealedAttachment } from '../../shell/lounge/screens/chat/SealedAttachment';
import { useVideoUrl } from '../../hooks/useVideoUrl';
import { ensureFileReachable } from '../../utils/fileDownload';
import * as words from '../../data/chat/encryptionWords';
import { png, storedFile, text, type Stored } from '../e2ee/chat/fileBytes';

const served = vi.hoisted(() => ({ fetch: vi.fn<(url: string) => Promise<Response>>() }));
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

function Tile({ file, onView }: { file: Awaited<ReturnType<typeof view>>; onView: () => void }) {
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

  it('has no address, and the file cache opens it here', async () => {
    const file = await view(png(1, 1), 'image/png');
    const { result } = renderHook(() => ({ url: useVideoUrl(file.id), cache: useFileCache() }), { wrapper });
    expect(result.current.url).toBeNull();
    await expect(ensureFileReachable(file.id)).rejects.toThrow();
    await expect(result.current.cache.fetchBlob(file.id)).resolves.toBe('blob:x');
    await expect(result.current.cache.fetchThumbnail(file.id)).rejects.toThrow();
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
    render(<Tile file={{ ...file, size: 26 * 1024 * 1024 }} onView={vi.fn()} />, { wrapper });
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
