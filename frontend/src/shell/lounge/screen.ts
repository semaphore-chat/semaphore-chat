/**
 * The Lounge screen contract (design report §4, PA-1).
 *
 * A registered route's module (`LoungeRoute.load`, under `lounge/screens/`) default-exports a
 * descriptor, not a component. The frame (`LoungeRoot`) renders the template the descriptor names and
 * the shell's own pieces around the screen's parts, so moving between two screens of one template
 * keeps the dock, the left island (its scroll and focus), the members island and the call bar mounted.
 * A descriptor is plain data a native shell can mirror.
 */
import { createContext, useContext, useLayoutEffect, type ComponentType, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import type { LoungeLinks } from './links';

/** Params of the matched pattern, as react-router's matchPath returns them. */
export type LoungeParams = Readonly<Partial<Record<string, string>>>;

export interface LoungeScreenProps {
  readonly params: LoungeParams;
}

/**
 * The screen's title for the route: the centre's label and what RouteFocus announces. A hook, so it
 * can read the data layer ("Couch Co-op"); null while it is not known (nothing is announced yet).
 * It runs in a component of its own per route, so two screens' hooks never mix.
 */
export type UseScreenTitle = (params: LoungeParams) => string | null;

/** The chat template (`ThreeIslands`): the shell's dock, left island, members and call bar around the screen's centre. */
export interface ThreeIslandsScreen {
  readonly template: 'threeIslands';
  /** Which of the shell's left islands shows: the community's channels and rooms, or the inbox. */
  readonly place: 'community' | 'inbox';
  /** Which pane a phone shows. */
  readonly phonePane: 'left' | 'centre';
  /** The screen's centre. Null: nothing yet (a screen that is only its left pane on a phone). */
  readonly Centre: ComponentType<LoungeScreenProps> | null;
  /** The right region: the shell's members island, the screen's own, or none. */
  readonly right: 'members' | ComponentType<LoungeScreenProps> | null;
  readonly useTitle: UseScreenTitle;
  /** Names the right island and its Sheet. Defaults to "Members" for the members island, else "Details". */
  readonly rightLabel?: string;
  /**
   * Test fixtures only (`/__lounge/...`): where the shell's community links lead, so a fixture's dock and
   * sheet stay on the fixture. A real screen leaves it out; the app's routes apply (`shell/lounge/links.ts`).
   */
  readonly links?: LoungeLinks;
}

/** No template: the screen fills the frame on its own (the marker). */
export interface BareScreen {
  readonly template: 'bare';
  /** The screen shows nothing (a redirect): no call bar under it either. */
  readonly blank?: boolean;
  readonly Body: ComponentType<LoungeScreenProps>;
  readonly useTitle: UseScreenTitle;
}

/**
 * The settings template (kit `SettingsLayout`): a screen's sections in the nav island and the chosen section in the
 * content island, with the shell's dock above the nav and the call bar under it (the guide's "Settings with side
 * navigation"; the call bar keeps the call's controls on screen, so nobody is deafened without a way back).
 */
export interface SettingsScreen {
  readonly template: 'settings';
  /**
   * Which dock item is current: a community's settings name their community (`:communityId`), a user's settings
   * none.
   */
  readonly place: 'community' | 'none';
  /** Which pane a phone shows: the list of sections, or one section. */
  readonly phonePane: 'nav' | 'content';
  /** The sections, usually ListRows, with the way out of settings first ("Back to Couch Co-op"). */
  readonly Nav: ComponentType<LoungeScreenProps>;
  /** Names the nav landmark. Defaults to "Settings sections". */
  readonly navLabel?: string;
  /** The section. It can pin a bar to the bottom of its island (unsaved changes) with `useSettingsFooter`. */
  readonly Content: ComponentType<LoungeScreenProps>;
  /** `full`: the section is a wide table, so no column cap (SettingsLayout's `width`). */
  readonly contentWidth?: 'full';
  /** Where a phone's content pane goes Back to: the list of sections. */
  readonly phoneBackTo: (params: LoungeParams) => string;
  readonly useTitle: UseScreenTitle;
  /** Test fixtures only, as `ThreeIslandsScreen.links`. */
  readonly links?: LoungeLinks;
}

/**
 * The stage template (a voice or video room, a call's video). At compact and wide the room is the centre of the three
 * islands, with the dock, the place's left island (the community's channels and rooms, as the Voice mock-up) and the
 * call bar beside it, and no right island; it keeps the same frame as the chat, so moving between a channel and a
 * room keeps those pieces mounted. On a phone it is the full stage: the room fills the frame with no dock bar. At every
 * width the frame leaves out its call bar on the room of the call you are in (`useShowsCall`), but only while the
 * stage's own call controls are mounted (`useStageCallControls`): a crashed or loading stage keeps the bar. The screen renders a kit `StageLayout` with `inIsland` (the template's island is the main at every width):
 * header, stage, strip and controls.
 */
export interface StageScreen {
  readonly template: 'stage';
  /** Which of the shell's left islands shows beside the room at compact and wide. */
  readonly place: 'community' | 'inbox';
  /** The room: a kit `StageLayout` with `inIsland`. */
  readonly Stage: ComponentType<LoungeScreenProps>;
  /**
   * Whether the room shown is the call you are in: with its controls (mute, deafen, Leave) mounted
   * (`useStageCallControls`), the frame then leaves its call bar out. A room you are not in (before joining, or another
   * room) keeps the bar.
   */
  readonly useShowsCall: (params: LoungeParams) => boolean;
  readonly useTitle: UseScreenTitle;
  /** Test fixtures only, as `ThreeIslandsScreen.links`. */
  readonly links?: LoungeLinks;
}

export type LoungeScreen = ThreeIslandsScreen | StageScreen | ChannelScreen | SettingsScreen | BareScreen;

/**
 * A channel's route (`/community/:communityId/channel/:channelId`): one path for a text channel and a voice channel, so
 * the screen is chosen by the channel's type. `chat` is a text channel's chat; `stage` is a voice channel's room. Both
 * render through the same frame (`ThreeIslandsFrame`), so a kind change or a move to another channel keeps the dock,
 * the left island and the call bar mounted.
 */
export interface ChannelScreen {
  readonly template: 'byChannel';
  /**
   * Which of the two the route shows: `stage` for a voice channel, `chat` otherwise. Null means the channel's type is
   * not known yet (the chat's loading rows; the frame keeps `chat` until told otherwise).
   */
  readonly useKind: (params: LoungeParams) => 'chat' | 'stage' | null;
  /**
   * The kind before `useKind` has reported, known without a hook (a plain function, so the frame reads it in the same
   * render): `stage` for a voice channel it already knows, else null (the chat). The first render of a link to the call
   * you are in is then the room, never the chat's loading rows.
   */
  readonly initialKind?: (params: LoungeParams) => 'chat' | 'stage' | null;
  readonly chat: ThreeIslandsScreen;
  readonly stage: StageScreen;
}

/**
 * Screen-to-frame state of the settings template. The frame owns the footer's lifetime: a section asks for it while it
 * renders one (`useSettingsFooter`), and the frame shows the slot only for the path it was asked for, so a footer
 * never outlives its section or reaches the next one.
 */
export interface SettingsChrome {
  /**
   * Asks for the footer slot on the current path and returns the call that gives it back. The slot shows only while
   * the path it was asked for is the current one.
   */
  showFooter(): () => void;
  /** Where the section portals its footer's content; null while the slot is not shown. */
  readonly footerTarget: HTMLElement | null;
  /** A section's footer (unsaved changes) is showing: leaving the section must not drop what it holds. */
  readonly hasFooter: boolean;
  /** The footer was flagged by an attempt to leave: it says so (`footerFlagged`). */
  readonly footerFlagged: boolean;
  /**
   * An attempt to leave while `hasFooter`: the footer shows "Careful — you have unsaved changes" and focus moves to
   * its Save button.
   */
  flagFooter(): void;
}

export const NO_SETTINGS_CHROME: SettingsChrome = {
  showFooter: () => () => undefined,
  footerTarget: null,
  hasFooter: false,
  footerFlagged: false,
  flagFooter: () => undefined,
};

export const SettingsChromeContext = createContext<SettingsChrome>(NO_SETTINGS_CHROME);

export function useSettingsChrome(): SettingsChrome {
  return useContext(SettingsChromeContext);
}

/**
 * For a settings section: pins `footer` (unsaved changes: "1 unsaved change", Reset, Save) to the bottom of the content
 * island while it is not null, or nothing. Render what it returns: the footer is portalled into the frame's slot from
 * the section's own tree, so it reads the section's context, and it goes when the section goes.
 */
export function useSettingsFooter(footer: ReactNode): ReactNode {
  const { showFooter, footerTarget } = useSettingsChrome();
  const wanted = footer !== null && footer !== undefined && footer !== false;
  // A layout effect: the slot comes before the first paint, and goes when the section is hidden by a Suspense fallback.
  useLayoutEffect(() => (wanted ? showFooter() : undefined), [wanted, showFooter]);
  return wanted && footerTarget !== null ? createPortal(footer, footerTarget) : null;
}

/** Stage-to-frame state of the stage template. */
export interface StageChrome {
  /**
   * The stage says its own call controls (mute, deafen, Leave) are mounted, and returns the call that takes it back.
   * Only on that evidence does the frame leave out its call bar for the call you are in.
   */
  registerCallControls(): () => void;
}

export const NO_STAGE_CHROME: StageChrome = { registerCallControls: () => () => undefined };

export const StageChromeContext = createContext<StageChrome>(NO_STAGE_CHROME);

/**
 * For the component of a stage that renders the call's controls: while it is mounted and shown, the frame leaves out
 * its own call bar on the room of the call you are in. A crash, a Suspense fallback (which hides the stage and runs
 * its layout effects' cleanups) or an unmount takes the evidence back, and the bar shows again.
 */
export function useStageCallControls(): void {
  const { registerCallControls } = useContext(StageChromeContext);
  useLayoutEffect(() => registerCallControls(), [registerCallControls]);
}

/**
 * A screen's own panel in the right region (design §3 PR 10e, B9): a thread or the pinned messages, shown in place
 * of the region's default content (the members) at compact and wide. At wide it is the right island; below wide it is
 * the right Sheet. The screen renders the panel's content itself, into `ScreenChrome.panelTarget` with a portal, so the
 * content keeps the screen's own state and context; the frame owns where it shows.
 */
export interface RightPanel {
  /** Names the right island and its Sheet ("Thread", "Pinned messages"). */
  readonly label: string;
  /** The content brings its own header, scrolling and padding (a thread: its list and composer). */
  readonly fill?: boolean;
  /** A conversation to write in (a thread): the right island is wider for it (the kit's `rightWide`). */
  readonly wide?: boolean;
  /** The frame asks the screen to close the panel: Escape at wide, or the Sheet's Escape, scrim or Close below. */
  readonly onClose: () => void;
  /**
   * Closes every panel the screen has stacked in the right region (a thread over a search), not only this one. The
   * frame uses it when the members are asked for, so they really show; absent, `onClose` is all there is.
   */
  readonly closeAll?: () => void;
}

/** Screen-to-frame state. */
export interface ScreenChrome {
  /**
   * Whether the right content shows. Until the user (or the screen) sets it, the template's default
   * holds: shown at wide, closed below. A screen's panel shows whatever this says.
   */
  readonly rightOpen: boolean;
  setRightOpen(open: boolean): void;
  /**
   * Opens the right content and moves focus into it once shown (a Members button that goes away as the island
   * appears hands focus to the island, never to the page).
   */
  showRight(): void;
  /** The screen's panel in the right region, or null for the region's default content. */
  readonly panel: RightPanel | null;
  /** Sets or clears the screen's panel. A screen clears its own when it goes (an effect's cleanup). */
  setPanel(panel: RightPanel | null): void;
  /** Where the screen portals the open panel's content; null while no panel is shown. */
  readonly panelTarget: HTMLElement | null;
}

/** What a part sees outside a frame (and the base a test spreads its own state over). */
export const NO_SCREEN_CHROME: ScreenChrome = {
  rightOpen: false,
  setRightOpen: () => undefined,
  showRight: () => undefined,
  panel: null,
  setPanel: () => undefined,
  panelTarget: null,
};

export const ScreenChromeContext = createContext<ScreenChrome>(NO_SCREEN_CHROME);

/** For a screen's parts: the frame's state they may change (a Members button in the centre header). */
export function useScreenChrome(): ScreenChrome {
  return useContext(ScreenChromeContext);
}
