/**
 * Layout Constants
 *
 * Centralized layout dimensions used across the application.
 * These values ensure consistent spacing and sizing.
 */

/**
 * Community rail width (left side, desktop), collapsed.
 */
export const SIDEBAR_WIDTH = 80;

/**
 * Default width of the channel sidebar next to the community rail (the
 * `TwoColumnLayout` sidebar in the community and DM views).
 */
export const CHANNEL_SIDEBAR_WIDTH = 280;

/**
 * Member list width (right sidebar)
 */
export const MEMBER_LIST_WIDTH = 240;

/**
 * Height of the "X is typing..." indicator that floats over the bottom of
 * the message list. The list reserves a spacer of this height after the
 * newest message so the indicator never covers it (no layout shift when
 * typing starts or stops).
 */
export const TYPING_INDICATOR_HEIGHT = 32;
