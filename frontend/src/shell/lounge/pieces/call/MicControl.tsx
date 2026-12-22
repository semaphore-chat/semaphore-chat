import type { JSX, Ref } from 'react';
import { Alert, IconButton, useAnnounce, type IconButtonSize } from '../../../../kit';
import type { CallBarModel } from '../../../../data/callBar';
import { micUnavailableReason } from './callBarLine';

/** The mic: tap to mute, or press and hold on a touch layout under push-to-talk. Unavailable when it can do nothing. */
export function MicControl({
  model,
  buttonRef,
  size,
}: {
  model: CallBarModel;
  buttonRef?: Ref<HTMLButtonElement>;
  /** The room's phone row has 48 px controls; the call bar keeps the kit default. */
  size?: IconButtonSize;
}): JSX.Element {
  const { mic, actions } = model;
  const announce = useAnnounce();
  const reason = micUnavailableReason(model);
  const sayWhy = reason === null ? undefined : () => announce(reason);
  // Shown live while the push-to-talk key (or a hold) transmits, even though the mic is otherwise off.
  const live = mic.on || mic.transmitting;
  if (mic.mode === 'holdToTalk' && !mic.blocked) {
    return (
      <IconButton
        ref={buttonRef}
        icon={live ? 'Mic' : 'MicOff'}
        label={mic.label}
        tip={mic.description ?? undefined}
        size={size}
        variant={mic.transmitting ? 'primary' : 'soft'}
        // Server-muted: a hold would transmit nothing (the model refuses it), so pressing only says why.
        aria-disabled={reason !== null}
        onUnavailablePress={sayWhy}
        hold={{
          onStart: () => {
            actions.holdStart();
          },
          onEnd: () => {
            actions.holdEnd();
          },
        }}
      />
    );
  }
  return (
    <IconButton
      ref={buttonRef}
      icon={live ? 'Mic' : 'MicOff'}
      label={mic.label}
      // The name stays "Mute" and pressed means muted (as the classic bar's aria-pressed); the tooltip says what a
      // press does now.
      tip={mic.description ?? reason ?? (mic.on ? 'Mute' : 'Unmute')}
      size={size}
      selected={!mic.on}
      aria-disabled={reason !== null}
      onUnavailablePress={sayWhy}
      onClick={reason === null ? actions.toggleMute : undefined}
    />
  );
}

/** A reconnect left the mic off: said beside the mic control until dismissed or the mic is on again. */
export function MicNotice({ model }: { model: CallBarModel }): JSX.Element | null {
  if (model.micNotice === null) return null;
  return (
    <Alert severity="warning" onClose={model.actions.dismissMicNotice}>
      {model.micNotice}
    </Alert>
  );
}
