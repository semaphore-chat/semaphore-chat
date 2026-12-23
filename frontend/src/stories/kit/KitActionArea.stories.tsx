/** `ActionArea`: a compact custom row that only offers actions (hover and focus are its whole look). */
import { ActionArea, Avatar, Icon, Island, Stack, Text } from '../../kit';
import { KitStage } from '../fixtures/kitStory';
import type { ModeName } from '../../theme/derive/derivePalette';

const noop = () => undefined;
const PEOPLE = ['dropbear', 'a very long name that will not fit on one line of a narrow island at all'];

const Body = ({ mode }: { mode: ModeName }) => (
  <KitStage mode={mode}>
    <div style={{ width: 288, maxWidth: '100%' }}>
      <Island padding="md">
        {PEOPLE.map((name) => (
          <ActionArea key={name} label={`Options for ${name}`} onOpenActions={noop}>
            <Stack direction="row" gap="sm">
              <Avatar name={name} size="xs" decorative />
              <div style={{ flex: 1, minWidth: 0 }}>
                <Text variant="meta" tone="secondary" truncate>
                  {name}
                </Text>
              </div>
              <Icon name="MicOff" size="sm" tone="secondary" label="Muted" />
            </Stack>
          </ActionArea>
        ))}
      </Island>
    </div>
  </KitStage>
);

export const Default = () => <Body mode="dark" />;
export const Light = () => <Body mode="light" />;
