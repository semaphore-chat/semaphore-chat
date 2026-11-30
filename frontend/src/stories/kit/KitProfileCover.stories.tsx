import type { ReactNode } from 'react';
import { Card, ProfileCover, Stack, Text, personColour } from '../../kit';
import type { IntensityName, ModeName } from '../../theme/derive/derivePalette';
import { bannerImage, initialsAvatar } from '../fixtures/avatars';
import { KitStage, Row } from '../fixtures/kitStory';

const Width = ({ children }: { children: ReactNode }) => <div style={{ width: 360, maxWidth: '100%' }}>{children}</div>;

const Grid = () => (
  <>
    <Row label="Banner and avatar, online">
      <Width>
        <ProfileCover name="Aiko Tanaka" colour={personColour('u-aiko')} bannerSrc={bannerImage('u-aiko')} avatarSrc={initialsAvatar('u-aiko', 'Aiko Tanaka')} presence="online" />
      </Width>
    </Row>
    <Row label="No pictures: initials, and the person's colour as the banner">
      <Width>
        <ProfileCover name="dropbear" colour={personColour('u-dropbear')} presence="offline" />
      </Width>
    </Row>
    <Row label="No colour (no id): the neutral fill">
      <Width>
        <ProfileCover name="?" />
      </Width>
    </Row>
    <Row label="On a Card, with the name under it">
      <Width>
        <Card padding="lg">
          <Stack gap="lg">
            <ProfileCover name="Aiko Tanaka" colour={personColour('u-aiko')} bannerSrc={bannerImage('u-aiko')} />
            <Text variant="title" as="h2">
              Aiko Tanaka
            </Text>
          </Stack>
        </Card>
      </Width>
    </Row>
  </>
);

const story = (mode: ModeName, base?: string, intensity?: IntensityName) => () => (
  <KitStage mode={mode} {...(base ? { base } : {})} {...(intensity ? { intensity } : {})}>
    <Grid />
  </KitStage>
);

/** A profile's banner with the avatar on its lower edge, with and without pictures, on the island and on a Card. */
export const Covers = story('dark');

/** The same in light mode. */
export const CoversLight = story('light');

/** The same in the tinted palette. */
export const CoversTinted = story('dark', '#0d9488', 'vibrant');
