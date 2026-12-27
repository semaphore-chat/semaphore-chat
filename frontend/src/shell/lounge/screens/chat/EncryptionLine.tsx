/** The lines of an encrypted chat (#1576): that encryption was turned on or off. */
import type { JSX } from 'react';
import { ChatLine } from '../../../../kit';
import type { RecordLine } from '../../../../e2ee/device';
import * as words from '../../../../data/chat/encryptionWords';

export interface LineReader {
  me: string;
  /** This browser's device. */
  device: string | null;
  /** The other person's name. */
  name: string;
}

export function EncryptionLine({ line, reader }: { line: RecordLine; reader: LineReader }): JSX.Element {
  const mine = line.user === reader.me;
  if (line.kind === 'on')
    return (
      <ChatLine
        icon="MessageSquareLock"
        title={words.ON_LINE}
        text={`${words.onLineBy(mine ? null : reader.name)} ${words.ON_LINE_SERVER} ${words.KEEP_A_COPY}`}
      />
    );
  if (line.kind === 'off_ignored') return <ChatLine tone="neutral" title={words.OFF_IGNORED} />;
  if (mine)
    return (
      <ChatLine icon="LockOpen" tone="warning" title={line.device === reader.device ? words.OFF_BY_ME : words.OFF_ELSEWHERE} />
    );
  return <ChatLine icon="LockOpen" tone="warning" title={words.offLine(reader.name)} text={words.OFF_LINE_HINT} />;
}
