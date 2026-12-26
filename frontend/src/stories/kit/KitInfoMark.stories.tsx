import { InfoMark } from '../../kit';
import { KitStage, Row } from '../fixtures/kitStory';

const Marks = () => (
  <Row label="a mark (press it for its sentence)">
    <InfoMark icon="History" label="Mike's replay includes voices" />
  </Row>
);

export const Mark = () => (
  <KitStage mode="dark">
    <Marks />
  </KitStage>
);

export const MarkLight = () => (
  <KitStage mode="light">
    <Marks />
  </KitStage>
);
