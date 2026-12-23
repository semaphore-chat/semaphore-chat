/**
 * Whether your screen share is being recorded for replay (`ReplayBufferProvider` says). Its own module: the new
 * shell reads it without the provider's recorder logic and the old shell's snackbar.
 */
import { createContext, useContext } from 'react';

export const ReplayBufferContext = createContext<{ isReplayBufferActive: boolean } | undefined>(undefined);

/** False where nothing manages the buffer (stories, tests). */
export const useReplayBufferActive = (): boolean => useContext(ReplayBufferContext)?.isReplayBufferActive ?? false;
