import { useState, type JSX, type ReactNode } from 'react';
import { PictureField, type PictureFieldProps, type PictureShape } from '../../kit';
import type { IntensityName, ModeName } from '../../theme/derive/derivePalette';
import { USER_PICTURE_MAX_BYTES } from '../../utils/pictureFile';
import { bannerImage, initialsAvatar } from '../fixtures/avatars';
import { KitStage, Row } from '../fixtures/kitStory';
import type { LadleStoryComponent } from '../fixtures/screenStory';
import { useDriver } from '../fixtures/edge/chat';
import { pickFile, testPicture } from '../fixtures/pictures';

const Width = ({ children }: { children: ReactNode }) => <div style={{ width: 480, maxWidth: '100%' }}>{children}</div>;

const Field = (props: Partial<PictureFieldProps> & Pick<PictureFieldProps, 'label' | 'noun' | 'shape'>) => (
  <Width>
    <PictureField picture={null} hasPicture={false} name="Aiko Tanaka" maxBytes={USER_PICTURE_MAX_BYTES} onPick={() => undefined} onRemove={() => undefined} {...props} />
  </Width>
);

/** The field without its own preview, as on the profile page, whose preview card shows both pictures. */
export const NoPreview = () => (
  <KitStage mode="dark">
    <Row label="Avatar">
      <Field label="Avatar" noun="avatar" shape="round" preview={false} hasPicture />
    </Row>
    <Row label="Banner, none yet">
      <Field label="Banner" noun="banner" shape="banner" preview={false} />
    </Row>
  </KitStage>
);

/** Picks a file the field refuses, so its error shows. */
function Refused(): JSX.Element {
  useDriver([() => pickFile('avatar', new File(['<svg/>'], 'logo.svg', { type: 'image/svg+xml' }))]);
  return <Field label="Avatar" noun="avatar" shape="round" />;
}

const Grid = () => {
  const [avatar] = useState(() => initialsAvatar('u-aiko', 'Aiko Tanaka'));
  return (
    <>
      <Row label="A person's picture">
        <Field label="Avatar" noun="avatar" shape="round" picture={avatar} hasPicture />
      </Row>
      <Row label="No picture yet">
        <Field label="Community picture" noun="picture" shape="rounded" helper="A square image of at least 128 × 128 looks best." />
      </Row>
      <Row label="A banner">
        <Field label="Banner" noun="banner" shape="banner" picture={bannerImage('u-aiko')} hasPicture />
      </Row>
      <Row label="No banner">
        <Field label="Banner" noun="banner" shape="banner" helper="A wide image, about 960 × 320." />
      </Row>
      <Row label="Uploading">
        <Field label="Avatar" noun="avatar" shape="round" picture={avatar} hasPicture busy disabled />
      </Row>
      <Row label="A file that can't be used">
        <Refused />
      </Row>
    </>
  );
};

const story = (mode: ModeName, base?: string, intensity?: IntensityName) => () => (
  <KitStage mode={mode} {...(base ? { base } : {})} {...(intensity ? { intensity } : {})}>
    <Grid />
  </KitStage>
);

/** The picture field: round, rounded and banner, with and without a picture, uploading, and a refused file. */
export const Fields = story('dark');

/** The same in light mode. */
export const FieldsLight = story('light');

/** The same in the tinted palette. */
export const FieldsTinted = story('dark', '#0d9488', 'vibrant');

/** A field that keeps what it is given, as a screen's draft does. */
function Kept({ noun, shape }: { noun: string; shape: PictureShape }): JSX.Element {
  const [file, setFile] = useState<File | null>(null);
  const label = noun.charAt(0).toUpperCase() + noun.slice(1);
  return <Field label={label} noun={noun} shape={shape} picture={file} hasPicture={file !== null} onPick={setFile} onRemove={() => setFile(null)} />;
}

const crop =
  (noun: string, shape: PictureShape, mode: ModeName = 'dark', { zoomed = false } = {}): LadleStoryComponent =>
  () => {
    const Story = () => {
      useDriver([
        () => testPicture().then((file) => void pickFile(noun, file)),
        () => document.querySelector('[role="application"] img') !== null,
        ...(zoomed
          ? [
              () => {
                const stage = document.querySelector<HTMLElement>('[role="application"]')!;
                for (let i = 0; i < 8; i += 1) stage.dispatchEvent(new KeyboardEvent('keydown', { key: '+', bubbles: true }));
              },
            ]
          : []),
      ]);
      return <Kept noun={noun} shape={shape} />;
    };
    return (
      <KitStage mode={mode}>
        <Story />
      </KitStage>
    );
  };

/** Fields that keep what is picked and cropped: try a picture of your own. */
export const Pick = () => (
  <KitStage mode="dark">
    <Row label="Avatar">
      <Kept noun="avatar" shape="round" />
    </Row>
    <Row label="Banner">
      <Kept noun="banner" shape="banner" />
    </Row>
  </KitStage>
);

/** The crop sheet for a person's picture: a round frame. */
export const CropAvatar = crop('avatar', 'round');
export const CropAvatarLight = crop('avatar', 'round', 'light');
/** A community's picture: a rounded square. */
export const CropCommunityPicture = crop('picture', 'rounded');
/** A banner: 3:1. */
export const CropBanner = crop('banner', 'banner');
export const CropBannerLight = crop('banner', 'banner', 'light');
/** A small phone: the whole frame, the slider and the actions show without scrolling. */
export const CropPhoneSmall = crop('avatar', 'round');
CropPhoneSmall.meta = { viewports: ['phone-small'] };
export const CropBannerPhoneSmall = crop('banner', 'banner');
CropBannerPhoneSmall.meta = { viewports: ['phone-small'] };
/** A phone held sideways: the slider goes beside the frame. */
export const CropPhoneLandscape = crop('avatar', 'round');
CropPhoneLandscape.meta = { viewports: ['phone-landscape'] };
export const CropBannerPhoneLandscape = crop('banner', 'banner');
CropBannerPhoneLandscape.meta = { viewports: ['phone-landscape'] };
/** Zoomed in. */
export const CropZoomed = crop('avatar', 'round', 'dark', { zoomed: true });

function Broken(): JSX.Element {
  useDriver([() => pickFile('avatar', new File(['not a picture'], 'broken.png', { type: 'image/png' }))]);
  return <Field label="Avatar" noun="avatar" shape="round" />;
}

/** A file that says it is a picture and can't be opened. */
export const CannotOpen = () => (
  <KitStage mode="dark">
    <Broken />
  </KitStage>
);
