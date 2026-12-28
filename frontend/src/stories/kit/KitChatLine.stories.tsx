import { Button, ChatLine } from '../../kit';
import { Row } from '../fixtures/kitStory';
import { ChatColumn, OnPalette } from './kitChatFixtures';
import { PALETTES } from './kitChatData';

const Body = () => (
  <ChatColumn width={390}>
    <Row label="A line">
      <ChatLine
        icon="MessageSquareLock"
        title="Messages from here on are encrypted"
        text="You turned this on. The person running the server can't read them."
      />
    </Row>
    <Row label="A warning">
      <ChatLine icon="LockOpen" tone="warning" title="pri turned encryption off" />
    </Row>
    <Row label="A long title wraps">
      <ChatLine tone="neutral" title="This chat's encryption settings changed after the server was restored." />
    </Row>
    <Row label="A card with a way out">
      <ChatLine
        variant="card"
        icon="MessageSquareLock"
        title="Encrypted messages are waiting"
        text="To read them here, open Semaphore Chat on a device you already use and say that this is you."
      >
        <Button variant="soft">I don't have my other devices</Button>
      </ChatLine>
    </Row>
    <Row label="A card with two ways out, stacked where they don't fit">
      <ChatLine variant="card" title="pri turned encryption off" text="Your app has stopped sending until you choose.">
        <Button variant="soft">Write without encryption</Button>
        <Button variant="primary">Turn it back on</Button>
      </ChatLine>
    </Row>
  </ChatColumn>
);

/** Lines and a card between messages, at phone width: the three tones, a wrapping title and a card with a button. */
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
