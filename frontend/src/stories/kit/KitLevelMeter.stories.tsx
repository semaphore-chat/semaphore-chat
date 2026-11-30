/**
 * The kit LevelMeter: empty, mid and full, each with and without a threshold mark, on the three palettes.
 */
import { LevelMeter } from '../../kit';
import { KitStage, Row } from '../fixtures/kitStory';

const CASES = [
  { label: 'Empty', value: 0, threshold: undefined },
  { label: 'Mid', value: 50, threshold: undefined },
  { label: 'Full', value: 100, threshold: undefined },
  { label: 'With a threshold: under it', value: 55, threshold: 80 },
  { label: 'With a threshold: over it', value: 92, threshold: 80 },
] as const;

const Body = () => (
  <>
    {CASES.map((entry) => (
      <Row key={entry.label} label={entry.label}>
        <div style={{ width: 360, maxWidth: '100%' }}>
          <LevelMeter label={entry.label} value={entry.value} threshold={entry.threshold} />
        </div>
      </Row>
    ))}
  </>
);

/** Empty, mid, full, and a threshold the level is under and over. */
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
