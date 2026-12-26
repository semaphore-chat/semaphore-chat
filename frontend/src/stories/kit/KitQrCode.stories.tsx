/**
 * The kit QrCode: black on white in every palette. Both sizes with a sign-in link of realistic length, the wait for the
 * text (same size, so nothing moves when it arrives), and a text no code can hold.
 */
import { QrCode } from '../../kit';
import { KitStage, Row } from '../fixtures/kitStory';

/** As long as a real sign-in link: a server address and a 43-character one-time secret. Not a real one. */
const LINK = 'https://chat.example.com/#/link?v=1&s=Zk3qP9sVbN1xT7mR4cW8yH2jL6dF0aGeUiOoKtBnQwE';
const LABEL = 'Code for your phone';

const Body = () => (
  <>
    <Row label="md">
      <QrCode text={LINK} label={LABEL} />
      <QrCode text={null} label={LABEL} />
    </Row>
    <Row label="sm">
      <QrCode text={LINK} label={LABEL} size="sm" />
      <QrCode text={null} label={LABEL} size="sm" />
    </Row>
    <Row label="Nothing to show">
      <QrCode text="" label={LABEL} size="sm" />
    </Row>
  </>
);

export const States = () => (
  <KitStage mode="dark">
    <Body />
  </KitStage>
);

export const StatesLight = () => (
  <KitStage mode="light">
    <Body />
  </KitStage>
);

export const StatesTinted = () => (
  <KitStage mode="dark" base="#0d9488" intensity="vibrant">
    <Body />
  </KitStage>
);
