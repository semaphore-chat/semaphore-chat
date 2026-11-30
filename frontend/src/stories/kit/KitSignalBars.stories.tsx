/**
 * The kit SignalBars: every lit count (0 to 3) in every tone (positive, warning, negative, unknown), on the three
 * palettes. The bars are one image named by their label and valueText ("Connection: positive, 2 of 3").
 */
import { SignalBars, Text, type SignalBarCount, type SignalTone } from '../../kit';
import { tokens } from '../../theme/generated/tokens';
import { KitStage, Row } from '../fixtures/kitStory';

const TONES: SignalTone[] = ['positive', 'warning', 'negative', 'unknown'];
const COUNTS: SignalBarCount[] = [0, 1, 2, 3];

const Body = () => (
  <>
    {TONES.map((tone) => (
      <Row key={tone} label={tone}>
        <div style={{ display: 'flex', alignItems: 'flex-end', gap: tokens.space.xl }}>
          {COUNTS.map((bars) => (
            <div
              key={bars}
              style={{ display: 'flex', flexDirection: 'column', alignItems: 'center', gap: tokens.space.sm }}
            >
              <SignalBars bars={bars} tone={tone} label="Connection" valueText={`${tone}, ${bars} of 3`} />
              <Text variant="small" tone="dim">
                {bars}
              </Text>
            </div>
          ))}
        </div>
      </Row>
    ))}
  </>
);

/** Every count of lit bars in every tone. */
export const All = () => (
  <KitStage mode="dark">
    <Body />
  </KitStage>
);

export const AllLight = () => (
  <KitStage mode="light">
    <Body />
  </KitStage>
);

export const AllTinted = () => (
  <KitStage mode="dark" base="#0d9488" intensity="vibrant">
    <Body />
  </KitStage>
);
