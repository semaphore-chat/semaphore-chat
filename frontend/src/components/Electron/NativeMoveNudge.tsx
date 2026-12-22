/** The classic shell's notice of the native app and its dialog (the new shell has them in its banner row and frame). */
import React, { lazy, Suspense } from 'react';
import { useElectronAPI } from '../../contexts/ElectronContext';
import { useNativeMoveDialog, useNativeMoveNotice } from '../../data/nativeMove';
import { ClassicOffer } from '../PWA/NativeAppNudge';

const NativeMoveClassic = lazy(() => import('./NativeMoveClassic'));

const Notice: React.FC = () => {
  const notice = useNativeMoveNotice();
  const dialog = useNativeMoveDialog();
  return (
    <>
      <ClassicOffer wanted={notice !== null} testId="native-move-offer" covered={dialog?.open}>
        {notice && <NativeMoveClassic kind="offer" notice={notice} />}
      </ClassicOffer>
      {dialog?.open && (
        <Suspense fallback={null}>
          <NativeMoveClassic kind="dialog" dialog={dialog} />
        </Suspense>
      )}
    </>
  );
};

/** Nothing (and no call, socket or chrome hooks) outside the desktop app. */
export const NativeMoveNudge: React.FC = () => (useElectronAPI() ? <Notice /> : null);
