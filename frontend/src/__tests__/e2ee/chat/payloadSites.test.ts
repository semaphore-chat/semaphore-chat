/** Every place that writes to a chat, by name. A new one has to be added here, and to the gate if it can reach a DM. */
import { describe, it, expect } from 'vitest';

const sources = import.meta.glob(['/src/**/*.{ts,tsx}', '!/src/__tests__/**', '!/src/api-client/**', '!/src/stories/**'], {
  query: '?raw',
  import: 'default',
  eager: true,
}) as Record<string, string>;

const files = (pattern: RegExp) =>
  Object.keys(sources)
    .filter((path) => pattern.test(sources[path]))
    .map((path) => path.replace('/src/', ''))
    .sort();

/** What writes, and the only files that may. */
const SITES: [string, RegExp, string[]][] = [
  ['a DM message, by socket or route', /ClientEvents\.SEND_DM\b|messagesControllerCreateDirectMessage/, ['e2ee/chat/post.ts']],
  // useMessageActions: channels only; a DM's edit goes to dmSend.editDm
  ['an edit', /messagesControllerUpdate(Mutation)?\b/, ['data/chat/useMessageActions.ts', 'e2ee/chat/post.ts']],
  ['a channel message', /ClientEvents\.SEND_MESSAGE\b|messagesControllerCreate\b/, ['hooks/useSendMessage.ts']],
  ['a thread reply', /ClientEvents\.SEND_THREAD_REPLY\b/, ['hooks/useSendThreadReply.ts']],
  // Each of these asks guardDm first, but for the encrypted upload, which takes no file it has not encrypted
  ['a file', /uploadFileWithProgress\(|fileUploadControllerUploadFile\b/, ['e2ee/chat/fileUpload.ts', 'utils/attachmentSend.ts', 'utils/uploadFileWithProgress.ts']],
  ['an attachment slot', /messagesControllerAddAttachment\b/, ['utils/attachmentSend.ts']],
  ['a reaction', /messagesControllerAddReaction/, ['data/chat/useMessageActions.ts']],
  ['a sealed reaction', /messagesControllerSetSealedReaction\b/, ['e2ee/chat/post.ts']],
  ['a shared clip', /livekitControllerShareClip/, ['data/clips.ts']],
  ['a captured replay', /livekitControllerCaptureReplayAsync/, ['data/replayCapture.ts']],
  // Typing, read marks and room joins: no words of a message
  ['a socket event', /\.emit\(/, ['hooks/useMessageVisibility.ts', 'hooks/useTypingEmitter.ts', 'socket-hub/useSocketHub.ts', 'utils/sendAck.ts']],
  ['a request by hand', /client\.(post|patch|put)\b/, []],
];

describe('payload sites', () => {
  it.each(SITES)('%s', (_name, pattern, allowed) => {
    expect(files(pattern)).toEqual(allowed);
  });

  it.each(['utils/attachmentSend.ts', 'data/chat/useMessageActions.ts', 'data/clips.ts', 'data/replayCapture.ts'])(
    '%s asks before it writes to a DM',
    (path) => expect(sources[`/src/${path}`]).toMatch(/guardDm\(/),
  );
});
