import { SeenLine } from '../../kit';
import { Row } from '../fixtures/kitStory';
import { ChatColumn, OnPalette } from './kitChatFixtures';
import { PALETTES } from './kitChatData';

const show = () => undefined;

const Body = () => (
  <ChatColumn width={390}>
    <Row label="One reader">
      <SeenLine names="Seen by aiko" />
    </Row>
    <Row label="Two">
      <SeenLine names="Seen by aiko, dropbear" tip="aiko, dropbear" onShow={show} />
    </Row>
    <Row label="Many">
      <SeenLine names="Seen by aiko, dropbear" more="+12" tip="aiko, dropbear and 12 more" onShow={show} />
    </Row>
    <Row label="Long names are cut, the count is not">
      <SeenLine
        names="Seen by Bartholomew Featherstonehaugh-Cholmondeley, Priscilla Featherstonehaugh"
        more="+128"
        tip="Bartholomew and others"
        onShow={show}
      />
    </Row>
  </ChatColumn>
);

/** "Seen by": one reader, two, many, long names at phone width. */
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
