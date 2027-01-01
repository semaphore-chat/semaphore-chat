/**
 * Files of encrypted messages as the chat's rows show them, decrypted for real in the browser from bytes made here:
 * loaded, asked for, loading and each way of failing. Then the sender's side: the tray, and the tiles of files on
 * their way into an encrypted message.
 */
import { useEffect, useRef, useState, type JSX } from 'react';
import { http, HttpResponse, type HttpHandler } from 'msw';
import { e2ee } from '@semaphore-chat/shared';
import { MessageRow, MessageText, Stack, Text } from '../../kit';
import * as words from '../../data/chat/encryptionWords';
import { makeThumb } from '../../e2ee/chat/fileUpload';
import { ChatComposer } from '../../shell/lounge/screens/chat/ChatComposer';
import type { DropInto } from '../../shell/lounge/screens/chat/composerDrop';
import { Uploads } from '../../shell/lounge/screens/chat/ChatRow';
import { EMPTY_MESSAGE_FIELDS, type Message } from '../../types/message.type';
import { resetPendingUploadsForTests, setPendingUpload, type PendingFile } from '../../utils/pendingUploadStore';
import { toAttachmentViews, type AttachmentView } from '../../data/chat/messageRowModel';
import { useAttachmentOpener } from '../../data/chat/useAttachmentOpener';
import { encryptFile } from '../../e2ee/crypto/file';
import { clearFiles, openFile, rememberFiles } from '../../e2ee/chat/files';
import { SealedAttachment } from '../../shell/lounge/screens/chat/SealedAttachment';
import { defineComponent } from '../fixtures/componentStory';
import { bigCommunityScenario } from '../fixtures/scenarios';
import { ChatColumn, OnPalette } from '../kit/kitChatFixtures';
import { PALETTES, text } from '../kit/kitChatData';

const MB = 1024 * 1024;
// Something on screen for the tiles to be near
const ROW = { current: document.body };
const noop = () => undefined;

/** What the fake server holds, and what it does instead of giving a file. */
const stored = new Map<string, Uint8Array<ArrayBuffer>>();
const answers = new Map<string, 'half' | 'damaged' | 'gone' | 'down'>();

const handlers: HttpHandler[] = [
  http.get('/api/file/:id', ({ params }) => {
    const id = String(params.id);
    const bytes = stored.get(id)!;
    switch (answers.get(id)) {
      case 'half':
        // Half the file, and then nothing more
        return new HttpResponse(new ReadableStream({ start: (c) => c.enqueue(bytes.slice(0, bytes.length >> 1)) }));
      case 'damaged':
        return HttpResponse.arrayBuffer(bytes.slice(0, -1).buffer);
      case 'gone':
        return new HttpResponse(null, { status: 404 });
      case 'down':
        return new HttpResponse(null, { status: 500 });
      default:
        return HttpResponse.arrayBuffer(bytes.slice().buffer);
    }
  }),
];

async function upload(content: Uint8Array): Promise<{ id: string; key: string; hash: string; size: number }> {
  const made = await encryptFile(content);
  if (!made.ok) throw new Error(made.error);
  const id = crypto.randomUUID();
  stored.set(id, made.value.stored as Uint8Array<ArrayBuffer>);
  return { id, key: e2ee.bytesToBase64Url(made.value.key), hash: e2ee.bytesToBase64Url(made.value.hash), size: content.length };
}

async function drawn(width: number, height: number, type: string, fill: string): Promise<Uint8Array> {
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const context = canvas.getContext('2d')!;
  context.fillStyle = fill;
  context.fillRect(0, 0, width, height);
  context.fillStyle = '#121214';
  context.beginPath();
  context.arc(width / 2, height / 2, Math.min(width, height) / 4, 0, Math.PI * 2);
  context.fill();
  const blob = await new Promise<Blob>((resolve) => canvas.toBlob((made) => resolve(made!), type));
  return new Uint8Array(await blob.arrayBuffer());
}

/** A second of silence. */
function wav(): Uint8Array {
  const samples = 8000;
  const bytes = new Uint8Array(44 + samples);
  const view = new DataView(bytes.buffer);
  const word = (at: number, value: string) => [...value].forEach((c, i) => (bytes[at + i] = c.charCodeAt(0)));
  word(0, 'RIFF');
  view.setUint32(4, 36 + samples, true);
  word(8, 'WAVEfmt ');
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, samples, true);
  view.setUint32(28, samples, true);
  view.setUint16(32, 1, true);
  view.setUint16(34, 8, true);
  word(36, 'data');
  view.setUint32(40, samples, true);
  return bytes.fill(128, 44);
}

interface Spec {
  name: string;
  mime: string;
  content: 'picture' | 'audio' | 'bytes';
  width?: number;
  height?: number;
  thumb?: boolean;
  /** The size the tile says, without the bytes to match: nothing of it is fetched. */
  claims?: number;
  answer?: 'half' | 'damaged' | 'gone' | 'down';
  /** A file the reader already asked for. */
  asked?: boolean;
}

async function build(message: string, specs: readonly Spec[]): Promise<AttachmentView[]> {
  const refs: e2ee.MessageFileRef[] = [];
  for (const spec of specs) {
    const content =
      spec.content === 'picture'
        ? await drawn(spec.width ?? 640, spec.height ?? 400, 'image/png', '#6FB1F5')
        : spec.content === 'audio'
          ? wav()
          : new TextEncoder().encode('the notes from friday'.repeat(100));
    const file = await upload(content);
    if (spec.answer) answers.set(file.id, spec.answer);
    const thumb = spec.thumb ? await upload(await drawn(320, 200, 'image/webp', '#FFA366')) : undefined;
    refs.push({
      ...file,
      size: spec.claims ?? file.size,
      name: spec.name,
      mime: spec.mime,
      ...(spec.width ? { width: spec.width, height: spec.height } : {}),
      ...(thumb ? { thumb } : {}),
    });
  }
  const views = toAttachmentViews(rememberFiles(message, refs));
  // The failure or the wait is then in the store, as after a press
  views.forEach((view, i) => {
    if (specs[i].asked) openFile(view.id, 'file').catch(noop);
  });
  return views;
}

interface Group {
  says: string;
  files: readonly Spec[];
}

function Rows({ groups }: { groups: readonly Group[] }): JSX.Element {
  const opener = useAttachmentOpener();
  const [built, setBuilt] = useState<AttachmentView[][] | null>(null);
  useEffect(() => {
    let live = true;
    clearFiles();
    void Promise.all(groups.map((group, i) => build(`story-${i}`, group.files))).then((all) => live && setBuilt(all));
    return () => {
      live = false;
    };
  }, [groups]);
  return (
    <OnPalette palette={PALETTES[0]}>
      <ChatColumn>
        {built?.map((files, i) => (
          <MessageRow
            key={groups[i].says}
            author="gracie"
            avatarColour="#FFA366"
            time="8:19 PM"
            body={<MessageText segments={text(groups[i].says)} />}
            attachments={
              <Stack gap="sm" align="start">
                {files.map((file) => (
                  <SealedAttachment key={file.id} file={file} row={ROW} opener={opener} pointerFirst={false} onView={noop} />
                ))}
              </Stack>
            }
          />
        ))}
      </ChatColumn>
    </OnPalette>
  );
}

const story = (groups: readonly Group[]) =>
  defineComponent(bigCommunityScenario, () => <Rows groups={groups} />, { maxWidth: false, extraHandlers: handlers });

const picture = (name: string, more: Partial<Spec> = {}): Spec => ({
  name,
  mime: 'image/png',
  content: 'picture',
  width: 640,
  height: 400,
  ...more,
});
const other = (name: string, mime: string, more: Partial<Spec> = {}): Spec => ({ name, mime, content: 'bytes', ...more });
const sound = (name: string, more: Partial<Spec> = {}): Spec => ({ name, mime: 'audio/wav', content: 'audio', ...more });
const video = (name: string, more: Partial<Spec> = {}): Spec => other(name, 'video/mp4', { width: 640, height: 360, ...more });

export const Pictures = story([
  { says: 'with a thumbnail', files: [picture('sunset.png', { thumb: true })] },
  { says: 'without one', files: [picture('ridge.png')] },
  { says: 'a page called a picture', files: [picture('not-a-picture.png', { content: 'bytes' })] },
]);

export const VideoAudioAndFile = story([
  { says: 'a video', files: [video('clip.mp4', { thumb: true })] },
  { says: 'audio', files: [sound('voice-note.wav')] },
  { says: 'audio loaded before: waits for a press', files: [sound('played.wav', { asked: true })] },
  { says: 'a file', files: [other('friday-plan.pdf', 'application/pdf')] },
]);

export const Over25MB = story([
  { says: 'a large picture', files: [picture('panorama.png', { claims: 30 * MB })] },
  { says: 'a large video', files: [video('the-whole-night.mp4', { claims: 180 * MB })] },
  {
    says: 'large audio and a large file',
    files: [sound('set.wav', { claims: 40 * MB }), other('backup.zip', 'application/zip', { claims: 900 * MB })],
  },
]);

export const Loading = story([
  { says: 'a picture', files: [picture('half.png', { answer: 'half' })] },
  { says: 'a video', files: [video('half.mp4', { answer: 'half', asked: true })] },
  {
    says: 'audio and a file',
    files: [sound('half.wav', { answer: 'half', asked: true }), other('half.pdf', 'application/pdf', { answer: 'half', asked: true })],
  },
]);

export const Damaged = story([
  { says: 'a picture', files: [picture('sunset.png', { answer: 'damaged' })] },
  { says: 'a video', files: [video('clip.mp4', { answer: 'damaged', asked: true })] },
  {
    says: 'audio and a file',
    files: [sound('voice-note.wav', { answer: 'damaged', asked: true }), other('friday-plan.pdf', 'application/pdf', { answer: 'damaged', asked: true })],
  },
]);

export const NotLoadedOrGone = story([
  { says: 'the server does not answer', files: [picture('sunset.png', { answer: 'down' })] },
  { says: 'gone', files: [picture('ridge.png', { answer: 'gone' })] },
  {
    says: 'rows',
    files: [
      other('friday-plan.pdf', 'application/pdf', { answer: 'down', asked: true }),
      other('old-plan.pdf', 'application/pdf', { answer: 'gone', asked: true }),
    ],
  },
]);

const LONG = 'the-very-long-name-of-a-recording-from-last-night-that-will-not-fit-on-one-line';

export const LongAndEmptyNames = story([
  { says: 'long names', files: [other(`${LONG}.pdf`, 'application/pdf'), picture(`${LONG}.png`, { claims: 30 * MB })] },
  { says: 'a long name that failed', files: [other(`${LONG}.zip`, 'application/zip', { answer: 'damaged', asked: true })] },
  { says: 'no name', files: [other('', 'application/octet-stream')] },
]);

export const TenFiles = story([
  {
    says: 'ten files',
    files: [
      picture('one.png', { thumb: true }),
      picture('two.png'),
      picture('tall.png', { width: 300, height: 900 }),
      video('four.mp4'),
      sound('five.wav'),
      ...['six', 'seven', 'eight', 'nine', 'ten'].map((name) => other(`${name}.txt`, 'text/plain')),
    ],
  },
]);

// Sending

type Going = Partial<PendingFile> & { name: string };

const pendingFile = ({ name, ...more }: Going, i: number): PendingFile => ({
  localId: `f${i}`,
  file: new File(['x'], name),
  name,
  size: 4 * MB,
  mimeType: 'application/pdf',
  previewUrl: null,
  status: 'waiting',
  progress: 0,
  fileId: null,
  error: null,
  ...more,
});

interface Sent {
  says: string;
  files: readonly Going[];
  /** Files of a message already stored readable; else of one that is posted after them. */
  stored?: boolean;
  unsent?: boolean;
  /** Why it was not sent. */
  reason?: string;
}

function Sending({ rows }: { rows: readonly Sent[] }): JSX.Element {
  const [ready, setReady] = useState(false);
  useEffect(() => {
    resetPendingUploadsForTests();
    rows.forEach((row, i) =>
      setPendingUpload({
        clientId: `pending-story-${i}`,
        messageId: row.stored ? `story-sent-${i}` : null,
        hasText: true,
        sealed: !row.stored,
        files: row.files.map(pendingFile),
      }),
    );
    setReady(true);
    return resetPendingUploadsForTests;
  }, [rows]);
  const message = (row: Sent, i: number): Message => ({
    ...EMPTY_MESSAGE_FIELDS,
    id: row.stored ? `story-sent-${i}` : `pending-story-${i}`,
    clientId: `pending-story-${i}`,
    directMessageGroupId: 'story-dm',
    authorId: 'me',
    sentAt: new Date().toISOString(),
    spans: [],
    attachments: [],
    reactions: [],
    ...(row.unsent ? { sendStatus: 'failed' as const } : {}),
  });
  return (
    <OnPalette palette={PALETTES[0]}>
      <ChatColumn>
        {ready &&
          rows.map((row, i) => (
            <MessageRow
              key={row.says}
              author="you"
              avatarColour="#6FB1F5"
              time="8:20 PM"
              state={row.unsent ? 'failed' : row.stored ? undefined : 'pending'}
              failedReason={row.reason}
              body={<MessageText segments={text(row.says)} />}
              attachments={
                row.files.length > 0 ? (
                  <Stack gap="sm" align="start">
                    <Uploads message={message(row, i)} />
                  </Stack>
                ) : undefined
              }
            />
          ))}
      </ChatColumn>
    </OnPalette>
  );
}

const sending = (rows: readonly Sent[]) =>
  defineComponent(bigCommunityScenario, () => <Sending rows={rows} />, { maxWidth: false });

export const Encrypting = sending([
  {
    says: 'two at a time, the rest wait',
    files: [
      { name: 'the-whole-night.mp4', status: 'encrypting' },
      { name: `${LONG}.pdf`, status: 'encrypting' },
      { name: 'friday-plan.pdf' },
    ],
  },
]);

export const UploadingEncrypted = sending([
  {
    says: 'one is there, one on its way',
    files: [
      { name: 'friday-plan.pdf', status: 'ready', progress: 1 },
      { name: 'the-whole-night.mp4', status: 'uploading', progress: 0.4 },
    ],
  },
]);

export const FailedToSend = sending([
  {
    says: 'one failed, the other waits',
    files: [
      { name: 'friday-plan.pdf', status: 'ready', progress: 1 },
      { name: 'backup.zip', status: 'failed', error: 'Storage quota exceeded' },
      { name: 'moved-away.txt', status: 'failed', error: words.FILE_UNREADABLE, errorKind: 'gone' },
    ],
  },
  { says: 'the message was not sent', unsent: true, files: [{ name: 'friday-plan.pdf', status: 'ready', progress: 1 }] },
]);

export const TurnedOnMidway = sending([
  {
    says: 'encryption was turned on while these went up',
    stored: true,
    files: [
      { name: 'friday-plan.pdf', status: 'failed', error: words.FILE_CHAT_ENCRYPTED, errorKind: 'plain' },
      { name: `${LONG}.zip`, status: 'failed', error: words.FILE_CHAT_ENCRYPTED, errorKind: 'plain' },
    ],
  },
]);

export const WaitingToUpload = sending([
  { says: 'waiting for encryption to be on', unsent: true, files: [{ name: 'friday-plan.pdf' }] },
]);

export const OtherTabTooOld = sending([
  {
    says: 'the tab that does the encryption runs an older version',
    unsent: true,
    reason: words.RELOAD_FOR_FILES,
    files: [{ name: 'friday-plan.pdf', status: 'ready', progress: 1 }],
  },
]);

export const CanceledDownToText = sending([{ says: 'the file was canceled, the words still go', files: [] }]);

function Tray(): JSX.Element {
  const input = useRef<HTMLTextAreaElement>(null);
  const into: DropInto = useRef(null);
  useEffect(() => {
    into.current?.([
      new File(['x'], 'friday-plan.pdf', { type: 'application/pdf' }),
      new File(['x'], `${LONG}.zip`, { type: 'application/zip' }),
    ]);
  }, []);
  return (
    <OnPalette palette={PALETTES[0]}>
      <ChatComposer
        target={{ kind: 'dm', dmGroupId: 'story-dm' }}
        me="me"
        inputRef={input}
        replyTo={null}
        onCancelReply={noop}
        dropInto={into}
        encrypted={{ label: words.encryptedMessageTo('gracie') }}
      />
    </OnPalette>
  );
}

export const TrayOfEncryptedChat = defineComponent(bigCommunityScenario, () => <Tray />, { maxWidth: false });

/** What the sender's browser makes of a large picture with see-through parts: its type, size and corner. */
function Thumbnail(): JSX.Element {
  const [made, setMade] = useState<{ says: string; url: string } | null>(null);
  useEffect(() => {
    let url = '';
    void (async () => {
      const canvas = document.createElement('canvas');
      canvas.width = 1600;
      canvas.height = 1000;
      const context = canvas.getContext('2d')!;
      context.fillStyle = '#6FB1F5';
      context.fillRect(400, 250, 800, 500);
      const source = await new Promise<Blob>((resolve) => canvas.toBlob((blob) => resolve(blob!), 'image/png'));
      const thumb = (await makeThumb(new File([source], 'a.png', { type: 'image/png' })))?.thumb;
      if (!thumb) return setMade({ says: 'none', url: '' });
      const image = new Image();
      url = URL.createObjectURL(thumb.blob);
      image.src = url;
      await image.decode();
      context.clearRect(0, 0, 1600, 1000);
      context.drawImage(image, 0, 0);
      const corner = context.getImageData(1, 1, 1, 1).data;
      setMade({ says: `${thumb.blob.type} ${image.naturalWidth}x${image.naturalHeight} corner ${corner.join(',')}`, url });
    })();
    return () => URL.revokeObjectURL(url);
  }, []);
  return (
    <OnPalette palette={PALETTES[0]}>
      {made && (
        <Stack gap="sm" align="start">
          <Text>{made.says}</Text>
          <img src={made.url} alt="" width={320} />
        </Stack>
      )}
    </OnPalette>
  );
}

export const MadeThumbnail = defineComponent(bigCommunityScenario, () => <Thumbnail />, { maxWidth: false });
