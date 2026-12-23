/** The kit's VideoPreview: the video box a screen drives itself (the replay trim), idle, loading and failed. */
import { Alert, Button, VideoPreview } from '../../kit';
import { KitStage } from '../fixtures/kitStory';

const retry = () => undefined;

function Body({ busy = false, failed = false }: { busy?: boolean; failed?: boolean }) {
  return (
    <div style={{ width: '100%', maxWidth: 480 }}>
      <VideoPreview label="Replay buffer preview" busy={busy}>
        {failed ? (
          <Alert severity="danger" action={{ label: 'Retry', onClick: retry }}>
            Could not load the video preview. Please try again.
          </Alert>
        ) : undefined}
      </VideoPreview>
      <Button variant="ghost" onClick={retry}>
        Under the preview
      </Button>
    </div>
  );
}

export default { title: 'Kit/VideoPreview' };

export const Idle = () => (
  <KitStage>
    <Body />
  </KitStage>
);
export const Busy = () => (
  <KitStage>
    <Body busy />
  </KitStage>
);
export const Failed = () => (
  <KitStage>
    <Body failed />
  </KitStage>
);
