/**
 * The classic shell's "Try the new design" notice strip (`NewDesignBanner`, mounted by `ClassicShell`) over real
 * screens, at phone width in dark and light, and on the tablet and desktop layouts. The edge-screen harness
 * does not mount `ClassicShell`, so the story mounts the banner as an overlay, like the other app chrome.
 */
import { useThemeSync } from '../../../hooks/useThemeSync';
import { ClickOnMount } from '../../fixtures/interactions';
import { findButtonByIconTestId } from '../../fixtures/domQueries';
import { NewDesignBanner } from '../../../components/PWA/NewDesignBanner';
import { edgeScreen } from '../../fixtures/edge/states';
import { bigCommunityScenario, generalChannel, primaryCommunity, primaryVoiceChannel } from '../../fixtures/scenarios';

const s = bigCommunityScenario;
const chatPath = `/community/${primaryCommunity.id}/channel/${generalChannel.id}`;
/** The banner waits for the account settings, which the app shell's `useThemeSync` applies. */
function SyncedBanner() {
  useThemeSync();
  return <NewDesignBanner />;
}

const banner = <SyncedBanner />;

/** Dark, in a channel, phone width (the narrowest layout): the strip above the app bar, its text cut with an ellipsis. */
export const BannerPhone = edgeScreen(s, chatPath, { overlay: banner });
BannerPhone.meta = { viewports: ['phone'] };

/** Light, in a channel, phone width. */
export const BannerPhoneLight = edgeScreen(s, chatPath, {
  overlay: banner,
  theme: { mode: 'light', accentColor: 'teal', intensity: 'minimal' },
});
BannerPhoneLight.meta = { viewports: ['phone'] };

/** The short phone viewport, over the Messages list and the bottom nav. */
export const BannerPhoneShort = edgeScreen(s, '/direct-messages', { overlay: banner });
BannerPhoneShort.meta = { viewports: ['phone-short'] };

/**
 * Tablet and desktop, members list open on desktop: the strip across the top of the window, with the rail, the
 * channel header, the messages and the members list all starting below it.
 */
export const BannerWide = edgeScreen(s, chatPath, { overlay: banner });
BannerWide.meta = { viewports: ['tablet', 'desktop', 'desktop-1280'] };

/** Desktop with the pinned-messages panel docked in place of the members list. */
export const BannerDockedPanel = edgeScreen(s, chatPath, {
  overlay: (
    <>
      <ClickOnMount find={() => findButtonByIconTestId('PushPinIcon')} />
      {banner}
    </>
  ),
});
BannerDockedPanel.meta = { viewports: ['desktop'] };

/** In a call: the voice bar and the float card at the bottom, the strip at the top; neither covers the other. */
export const BannerInCall = edgeScreen(s, chatPath, { overlay: banner, voice: true });
BannerInCall.meta = { viewports: ['tablet', 'desktop'] };

/** A voice channel's page: the strip above it. */
export const BannerVoiceRoom = edgeScreen(s, `/community/${primaryCommunity.id}/channel/${primaryVoiceChannel.id}`, {
  overlay: banner,
});
BannerVoiceRoom.meta = { viewports: ['phone', 'tablet', 'desktop'] };

/** Settings: the strip above it. */
export const BannerSettings = edgeScreen(s, '/settings', { overlay: banner });
BannerSettings.meta = { viewports: ['phone', 'tablet', 'desktop'] };
