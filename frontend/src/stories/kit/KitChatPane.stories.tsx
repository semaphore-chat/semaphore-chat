import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react';
import {
  AttachmentTile,
  ChatPane,
  type ChatPaneCallSize,
  Composer,
  IconButton,
  Island,
  JumpToLatest,
  ListSeparator,
  MediaTile,
  MessageRow,
  MessageText,
  Text,
  TypingLine,
} from '../../kit';
import MessageListCore, { type MessageRowContext } from '../../features/chat/MessageListCore';
import type { Message } from '../../types/message.type';
import { EMPTY_MESSAGE_FIELDS } from '../../types/message.type';
import { OnPalette } from './kitChatFixtures';
import { PALETTES, noop, text } from './kitChatData';

/** A centre island of a phone's size: the pane fills it. */
const Frame = ({ children, height = 640 }: { children: ReactNode; height?: number }) => (
  <div style={{ width: 390, maxWidth: '100%', height }}>
    <Island as="div" padding="none" scroll>
      {children}
    </Island>
  </div>
);

const Header = () => (
  <div style={{ display: 'flex', alignItems: 'center', gap: 8, padding: 8 }}>
    <IconButton icon="ArrowLeft" label="Back" onClick={noop} />
    <Text variant="title" as="h1" truncate>
      # lobby
    </Text>
  </div>
);

const Rows = () => (
  <div style={{ flex: 1, minHeight: 0, overflowY: 'auto', paddingBottom: 32 }}>
    <ListSeparator variant="day" label="Today" />
    {['first', 'second', 'third', 'fourth', 'fifth', 'sixth', 'seventh'].map((word, i) => (
      <MessageRow key={word} author={i % 2 ? 'aiko' : 'dropbear'} avatarColour={i % 2 ? '#FF8FB8' : '#5FD49A'} time={`8:${10 + i} PM`} body={<MessageText segments={text(`the ${word} message of a busy evening`)} />} />
    ))}
    <ListSeparator variant="unread" label="New" />
    <MessageRow author="gracie" avatarColour="#FFA366" time="8:30 PM" body={<MessageText segments={text('the first one not read yet')} />} />
  </div>
);

const Body = ({ composer }: { composer: boolean }) => (
  <Frame>
    <ChatPane
      header={<Header />}
      list={<Rows />}
      typing={<TypingLine names={['aiko', 'dropbear']} />}
      jump={<JumpToLatest onJump={noop} newCount={3} />}
      announcement="3 new messages"
      composer={composer ? <Composer label="Message #lobby" value="" onChange={noop} onSubmit={noop} cap="phone" /> : undefined}
    />
  </Frame>
);

/** Header, list with day and unread separators, the typing line and Jump to latest floating over its bottom. */
export const Conversation = () => (
  <OnPalette palette={PALETTES[0]}>
    <Body composer={false} />
  </OnPalette>
);

export const ConversationLight = () => (
  <OnPalette palette={PALETTES[1]}>
    <Body composer={false} />
  </OnPalette>
);

export const ConversationTinted = () => (
  <OnPalette palette={PALETTES[2]}>
    <Body composer={false} />
  </OnPalette>
);

/** With a composer under the list (the composer arrives with the chat's second step). */
export const WithComposer = () => (
  <OnPalette palette={PALETTES[0]}>
    <Body composer />
  </OnPalette>
);

/** A thread over its channel: the channel stays mounted, hidden and inert, under the cover. */
const CoveredPane = () => {
  const [open, setOpen] = useState(true);
  return (
    <Frame>
      <ChatPane
        header={<Header />}
        list={<Rows />}
        typing={<TypingLine names={[]} />}
        announcement=""
        composer={<Composer label="Message #lobby" value="draft kept underneath" onChange={noop} onSubmit={noop} cap="phone" />}
        cover={
          open ? (
            <ChatPane
              header={
                <div style={{ display: 'flex', alignItems: 'center', gap: 8, padding: 8 }}>
                  <IconButton icon="ArrowLeft" label="Back to #lobby" onClick={() => setOpen(false)} />
                  <Text variant="title" as="h1" truncate>
                    Thread
                  </Text>
                </div>
              }
              list={
                <div style={{ flex: 1, minHeight: 0, overflowY: 'auto' }}>
                  <MessageRow author="aiko" avatarColour="#FF8FB8" time="8:10 PM" body={<MessageText segments={text('the message the thread is about')} />} />
                  <ListSeparator variant="day" label="2 replies" />
                  <MessageRow author="dropbear" avatarColour="#5FD49A" time="8:12 PM" body={<MessageText segments={text('a reply')} />} />
                  <MessageRow author="gracie" avatarColour="#FFA366" time="8:14 PM" body={<MessageText segments={text('another reply')} />} />
                </div>
              }
              composer={<Composer label="Reply in thread" value="" onChange={noop} onSubmit={noop} cap="phone" />}
            />
          ) : undefined
        }
      />
    </Frame>
  );
};

export const Covered = () => (
  <OnPalette palette={PALETTES[0]}>
    <CoveredPane />
  </OnPalette>
);

export const CoveredLight = () => (
  <OnPalette palette={PALETTES[1]}>
    <CoveredPane />
  </OnPalette>
);

// --- a call at the top of the conversation (a DM call) ------------------------------------------------------

/** What a call puts in the slot: two tiles on its stage, filling the box it is given. */
const CallStage = () => (
  <>
    <button type="button" style={{ alignSelf: 'flex-start', margin: 8 }}>
      Mute
    </button>
    <CallTiles />
  </>
);

const CallTiles = () => (
  <div
    style={{
      flex: 1,
      minHeight: 0,
      display: 'flex',
      alignItems: 'center',
      justifyContent: 'center',
      gap: 12,
      padding: 12,
      boxSizing: 'border-box',
      containerType: 'size',
    }}
  >
    {['aiko', 'you'].map((name) => (
      <div key={name} style={{ width: 'min(48cqw, calc(100cqh * 16 / 9))' }}>
        <MediaTile kind="avatar" label={name} />
      </div>
    ))}
  </div>
);

/** The size and the ratio are state, as a screen keeps them (the ratio saved by the caller). */
const CallPane = ({
  size: initialSize = 'split',
  ratio = 0.5,
  long = false,
  keys = false,
}: {
  size?: ChatPaneCallSize;
  ratio?: number;
  long?: boolean;
  /** Alt+1, Alt+2, Alt+3 set split, full, hidden (the browser test changes the size while the focus is in the pane). */
  keys?: boolean;
}) => {
  const [callRatio, setCallRatio] = useState(ratio);
  const [size, setSize] = useState<ChatPaneCallSize>(initialSize);
  useEffect(() => {
    if (!keys) return undefined;
    const on = (event: KeyboardEvent) => {
      const next = ({ Digit1: 'split', Digit2: 'full', Digit3: 'hidden' } as const)[event.code as 'Digit1'];
      if (event.altKey && next !== undefined) setSize(next);
    };
    window.addEventListener('keydown', on);
    return () => window.removeEventListener('keydown', on);
  }, [keys]);
  return (
    <div style={{ width: 720, maxWidth: '100%', height: 640 }}>
      <Island as="div" padding="none" scroll>
        <ChatPane
          header={<Header />}
          call={<CallStage />}
          callSize={size}
          callRatio={callRatio}
          onCallRatio={setCallRatio}
          list={long ? <LongRows /> : <Rows />}
          typing={<TypingLine names={['aiko']} />}
          jump={<JumpToLatest onJump={noop} newCount={3} />}
          announcement="3 new messages"
          composer={<Composer label="Message aiko" value="" onChange={noop} onSubmit={noop} cap="phone" />}
        />
      </Island>
    </div>
  );
};

const LongRows = () => (
  <div style={{ flex: 1, minHeight: 0, overflowY: 'auto', paddingBottom: 32 }}>
    {Array.from({ length: 60 }, (_, i) => (
      <MessageRow
        key={i}
        author={i % 2 ? 'aiko' : 'dropbear'}
        avatarColour={i % 2 ? '#FF8FB8' : '#5FD49A'}
        time={`8:${String(i % 60).padStart(2, '0')} PM`}
        body={<MessageText segments={text(`message ${i}: a long chat keeps scrolling inside the lower part of the pane`)} />}
      />
    ))}
  </div>
);

/** The call above the list with the separator between them (half and half). */
export const CallSplit = () => (
  <OnPalette palette={PALETTES[0]}>
    <CallPane />
  </OnPalette>
);
export const CallSplitLight = () => (
  <OnPalette palette={PALETTES[1]}>
    <CallPane />
  </OnPalette>
);
/** The call at its largest (75%), and at its smallest (25%). */
export const CallSplitLargest = () => (
  <OnPalette palette={PALETTES[0]}>
    <CallPane ratio={0.75} />
  </OnPalette>
);
export const CallSplitSmallest = () => (
  <OnPalette palette={PALETTES[0]}>
    <CallPane ratio={0.25} />
  </OnPalette>
);
/** A long chat under the call: only the lower part scrolls. */
export const CallSplitLongChat = () => (
  <OnPalette palette={PALETTES[0]}>
    <CallPane long />
  </OnPalette>
);
/** The call fills the pane under the header; the list and composer are hidden and inert. */
export const CallFull = () => (
  <OnPalette palette={PALETTES[0]}>
    <CallPane size="full" />
  </OnPalette>
);
export const CallFullLight = () => (
  <OnPalette palette={PALETTES[1]}>
    <CallPane size="full" />
  </OnPalette>
);
/** The size changes by Alt+1, Alt+2, Alt+3 (split, full, hidden): the focus moves with it. */
export const CallSizeKeys = () => (
  <OnPalette palette={PALETTES[0]}>
    <CallPane keys />
  </OnPalette>
);
/** The call hidden: the pane is the conversation alone (the screen shows its own strip). */
export const CallHidden = () => (
  <OnPalette palette={PALETTES[0]}>
    <CallPane size="hidden" />
  </OnPalette>
);

const COUNT = 2000;
const START = Date.UTC(2026, 10, 1, 12, 0, 0);
const AUTHORS = ['aiko', 'dropbear', 'gracie', 'kwam3'];
const COLOURS = ['#FF8FB8', '#5FD49A', '#FFA366', '#6FB1F5'];
const picture =
  'data:image/svg+xml;utf8,' +
  encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 9"><rect width="16" height="9" fill="#6FB1F5"/></svg>');

function longHistory(): Message[] {
  return Array.from({ length: COUNT }, (_, i) => ({
    ...EMPTY_MESSAGE_FIELDS,
    id: `m-${i}`,
    channelId: 'c-1',
    authorId: AUTHORS[Math.floor(i / 3) % AUTHORS.length],
    sentAt: new Date(START + i * 7 * 60_000).toISOString(),
    spans: [{ type: 'PLAINTEXT', text: `message ${i}: ${'words that fill a line or two of a phone column '.repeat((i % 3) + 1)}` }],
    attachments:
      i % 10 === 9 || i === 1998
        ? [{ id: `f-${i}`, filename: `shot-${i}.png`, fileType: 'IMAGE', size: 1024, width: 1600, height: 900 } as Message['attachments'][number]]
        : [],
    reactions: [],
  })) as Message[];
}

function LongRow({ message, ctx }: { message: Message; ctx: MessageRowContext }) {
  const who = AUTHORS.indexOf(message.authorId ?? '');
  return (
    <>
      {ctx.showDaySeparator && <ListSeparator variant="day" label={new Date(message.sentAt).toDateString()} />}
      <MessageRow
        author={message.authorId ?? ''}
        avatarColour={COLOURS[who]}
        time={new Date(message.sentAt).toISOString().slice(11, 16)}
        continued={ctx.grouped}
        body={<MessageText segments={text(message.spans[0]?.text ?? '')} />}
        attachments={
          message.attachments.length > 0 ? (
            <AttachmentTile kind="image" name={message.attachments[0].filename} src={picture} width={1600} height={900} onOpen={noop} />
          ) : undefined
        }
        focus={{ tabStop: ctx.isRovingFocused, onKeyDown: (e) => ctx.onRovingKeyDown(e as never, ctx.index), onFocus: () => ctx.onRovingFocus(ctx.index) }}
      />
    </>
  );
}

/** 2,000 kit rows (200 with sized images) on the shared list core: the long-list performance check. */
export const LongHistory = () => {
  const messages = useMemo(longHistory, []);
  const [atBottom, setAtBottom] = useState(true);
  const renderRow = useCallback((message: Message, ctx: MessageRowContext) => <LongRow message={message} ctx={ctx} />, []);
  return (
    <OnPalette palette={PALETTES[0]}>
      <Frame height={700}>
        <ChatPane
          header={<Header />}
          list={
            <MessageListCore
              orderedMessages={messages}
              renderRow={renderRow}
              isLoadingMore={false}
              unreadCount={0}
              lastReadIndex={-1}
              resetKey="c-1"
              onAtBottomChange={setAtBottom}
            />
          }
          jump={atBottom ? undefined : <JumpToLatest onJump={noop} />}
          composer={<Composer label="Message #lobby" value="" onChange={noop} onSubmit={noop} cap="phone" />}
        />
      </Frame>
    </OnPalette>
  );
};
