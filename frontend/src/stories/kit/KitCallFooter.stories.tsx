/**
 * The kit's CallFooter: the call slot under a screen with no islands. The screen above takes what is left and
 * scrolls; the footer keeps its own height, centred and no wider than the wide single column.
 */
import { AppFrame, Button, CallFooter, Card, IconButton, ListRow, SingleColumn, Stack } from '../../kit';
import type { ModeName } from '../../theme/derive/derivePalette';
import { KitFrameStage } from '../fixtures/kitStory';

function Under({ mode = 'dark' }: { mode?: ModeName }) {
  return (
    <KitFrameStage mode={mode}>
      <AppFrame>
        <SingleColumn title="A tall screen" width="wide">
          <Stack gap="sm">
            {Array.from({ length: 12 }, (_, i) => (
              <Button key={i}>{`Action ${i + 1}`}</Button>
            ))}
          </Stack>
        </SingleColumn>
        <CallFooter>
          <Card padding="md">
            <ListRow
              size="lg"
              strong
              primary="The bar"
              secondary="Under the screen, never over it"
              trailing={<IconButton icon="PhoneOff" label="Leave call" variant="danger" />}
            />
          </Card>
        </CallFooter>
      </AppFrame>
    </KitFrameStage>
  );
}

export const Bar = () => <Under />;
export const BarLight = () => <Under mode="light" />;
