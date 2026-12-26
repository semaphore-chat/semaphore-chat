import { useState } from 'react';
import { TrimTimeline } from '../../kit';
import type { ModeName } from '../../theme/derive/derivePalette';
import { formatPlaybackTime } from '../../utils/format';
import { KitStage } from '../fixtures/kitStory';

function Demo({ max, start, end, playhead }: { max: number; start: number; end: number; playhead?: number }) {
  const [range, setRange] = useState({ start, end });
  return (
    <div style={{ width: '100%', maxWidth: 560 }}>
      <TrimTimeline
        max={max}
        start={range.start}
        end={range.end}
        playhead={playhead}
        onStartChange={(value) => setRange((r) => ({ ...r, start: value }))}
        onEndChange={(value) => setRange((r) => ({ ...r, end: value }))}
        formatValue={formatPlaybackTime}
        hint={`Drag the green and red handles, or use the arrow keys, to set the clip. Buffer: ${formatPlaybackTime(max)} total`}
      />
    </div>
  );
}

const Sheet = ({ mode, base }: { mode: ModeName; base?: string }) => (
  <KitStage mode={mode} base={base}>
    <Demo max={252} start={192} end={252} playhead={210} />
    <Demo max={600} start={95} end={380} />
    <Demo max={18} start={0} end={18} />
    <Demo max={120} start={0} end={1} />
  </KitStage>
);

export default { title: 'Kit/Trim timeline' };

/** A four minute buffer, the longest, one shorter than a minute and the shortest selection. */
export const States = () => <Sheet mode="dark" />;
export const TrimTimelineLight = () => <Sheet mode="light" />;
export const TrimTimelineTinted = () => <Sheet mode="dark" base="#0d9488" />;
/** The longest buffer in a phone's width: the ruler has room for fewer labels. */
export const Narrow = () => (
  <KitStage>
    <div style={{ width: 240, maxWidth: '100%' }}>
      <Demo max={600} start={95} end={380} />
    </div>
  </KitStage>
);
