/**
 * The classic shell's "Try the new design?" banner (`NewDesignBanner`, mounted by `ClassicShell`) over real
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

/** Dark, in a channel, phone width: a compact card above the nav and composer. */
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
 * Tablet and desktop, members list open on desktop: the card sits in the chat column's bottom-right corner just
 * above the composer, clear of the channel sidebar, the user card and the members list.
 */
export const BannerWide = edgeScreen(s, chatPath, { overlay: banner });
BannerWide.meta = { viewports: ['tablet', 'desktop'] };

/**
 * Desktop with the pinned-messages panel docked (it takes the members list's place, so the list is hidden): the
 * card stays in the narrower chat column, off the panel.
 */
export const BannerDockedPanel = edgeScreen(s, chatPath, {
  overlay: (
    <>
      <ClickOnMount find={() => findButtonByIconTestId('PushPinIcon')} />
      {banner}
    </>
  ),
});
BannerDockedPanel.meta = { viewports: ['desktop'] };

/** A voice channel (no chat column): bottom-right of the page, above the bottom chrome. */
export const BannerVoiceRoom = edgeScreen(s, `/community/${primaryCommunity.id}/channel/${primaryVoiceChannel.id}`, {
  overlay: banner,
});
BannerVoiceRoom.meta = { viewports: ['tablet', 'desktop'] };

/** Settings (no chat column): bottom-right of the page. */
export const BannerSettings = edgeScreen(s, '/settings', { overlay: banner });
BannerSettings.meta = { viewports: ['tablet', 'desktop'] };
