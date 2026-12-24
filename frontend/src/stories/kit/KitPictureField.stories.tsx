import { useEffect, useRef, useState, type JSX, type ReactNode } from 'react';
import { PictureField, type PictureFieldProps } from '../../kit';
import type { IntensityName, ModeName } from '../../theme/derive/derivePalette';
import { bannerImage, initialsAvatar } from '../fixtures/avatars';
import { KitStage, Row } from '../fixtures/kitStory';

const Width = ({ children }: { children: ReactNode }) => <div style={{ width: 480, maxWidth: '100%' }}>{children}</div>;

const Field = (props: Partial<PictureFieldProps> & Pick<PictureFieldProps, 'label' | 'noun' | 'shape'>) => (
  <Width>
    <PictureField picture={null} hasPicture={false} name="Aiko Tanaka" onPick={() => undefined} onRemove={() => undefined} {...props} />
  </Width>
);

/** Picks a file the field refuses, so its error shows. */
function Refused(): JSX.Element {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const input = ref.current?.querySelector('input');
    if (!input) return;
    const data = new DataTransfer();
    data.items.add(new File(['<svg/>'], 'logo.svg', { type: 'image/svg+xml' }));
    input.files = data.files;
    input.dispatchEvent(new Event('change', { bubbles: true }));
  }, []);
  return (
    <div ref={ref}>
      <Field label="Avatar" noun="avatar" shape="round" />
    </div>
  );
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
