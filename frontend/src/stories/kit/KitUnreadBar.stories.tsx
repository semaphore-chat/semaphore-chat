import type { ReactNode } from 'react';
import { MessageRow, MessageText, UnreadBar } from '../../kit';
import { Row } from '../fixtures/kitStory';
import { ChatColumn, OnPalette } from './kitChatFixtures';
import { PALETTES, noop, text } from './kitChatData';

/** A list region (the positioned container the bar sits across) with a few rows under it. */
const Region = ({ children, width = 420 }: { children: ReactNode; width?: number }) => (
  <div style={{ width, maxWidth: '100%' }}>
    <ChatColumn width={width}>
      <div style={{ position: 'relative', height: 140, overflow: 'hidden' }}>
        {children}
        <MessageRow author="aiko" avatarColour="#FF8FB8" time="8:19 PM" body={<MessageText segments={text('the bar floats over the rows')} />} />
        <MessageRow author="dropbear" avatarColour="#5FD49A" time="8:21 PM" body={<MessageText segments={text('the list does not move for it')} />} />
      </div>
    </ChatColumn>
  </div>
);

const bar = (label: string) => <UnreadBar label={label} onJump={noop} onMarkRead={noop} />;

const Body = () => (
  <>
    <Row label="One">
      <Region>{bar('1 new message since 3:42 PM')}</Region>
    </Row>
    <Row label="Many">
      <Region>{bar('128 new messages since Yesterday')}</Region>
    </Row>
    <Row label="First unread not loaded">
      <Region>{bar('40 new messages')}</Region>
    </Row>
    <Row label="Long label">
      <Region>{bar('12 new messages since Friday, September 18, 2025 at a very late hour')}</Region>
    </Row>
    <Row label="Narrow">
      <Region width={280}>{bar('12 new messages since Sep 18, 2025')}</Region>
    </Row>
  </>
);

/** One, many, without a time, a label cut with an ellipsis, and a narrow list. */
export const States = () => (
  <OnPalette palette={PALETTES[0]}>
    <Body />
  </OnPalette>
);

export const StatesLight = () => (
  <OnPalette palette={PALETTES[1]}>
    <Body />
  </OnPalette>
);

export const StatesTinted = () => (
  <OnPalette palette={PALETTES[2]}>
    <Body />
  </OnPalette>
);
