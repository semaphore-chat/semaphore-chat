/**
 * Responsive breakpoint constants
 * Based on Material-UI breakpoint system with enhanced mobile/tablet support
 */

export const BREAKPOINTS = {
  xs: 0,      // Phone portrait
  sm: 600,    // Phone landscape
  md: 768,    // Tablet portrait (updated for better tablet detection)
  lg: 1024,   // Tablet landscape / Small desktop
  xl: 1200,   // Desktop
  xxl: 1536,  // Large desktop
} as const;

// Device-specific breakpoints
export const DEVICE_BREAKPOINTS = {
  PHONE: 600,           // < 600px = phone
  PHONE_LANDSCAPE: 768, // 600-768px = phone landscape
  TABLET: 1024,         // 768-1024px = tablet portrait
  TABLET_LANDSCAPE: 1200, // 1024-1200px = tablet landscape
  DESKTOP: 1200,        // >= 1200px = desktop
} as const;

export const MOBILE_MAX_WIDTH = DEVICE_BREAKPOINTS.TABLET - 1;  // 1023px (includes tablets)
export const PHONE_MAX_WIDTH = DEVICE_BREAKPOINTS.PHONE - 1;    // 599px
export const TABLET_MIN_WIDTH = DEVICE_BREAKPOINTS.PHONE;       // 600px
export const TABLET_MAX_WIDTH = DEVICE_BREAKPOINTS.DESKTOP - 1; // 1199px

/**
 * Whether the app runs as an installed PWA (`display-mode: standalone`, or the
 * legacy iOS `navigator.standalone` flag). Side-effect free; safe where
 * `matchMedia` is missing (SSR, jsdom).
 */
export const isStandaloneDisplayMode = (): boolean => {
  if (typeof window === 'undefined') return false;
  const mql = typeof window.matchMedia === 'function'
    ? window.matchMedia('(display-mode: standalone)')
    : null;
  if (mql?.matches) return true;
  return (
    typeof navigator !== 'undefined' &&
    (navigator as Navigator & { standalone?: boolean }).standalone === true
  );
};

/**
 * Touch target sizes (accessibility)
 */
export const TOUCH_TARGETS = {
  MINIMUM: 44,     // iOS HIG minimum
  RECOMMENDED: 48, // Material Design recommended
  COMFORTABLE: 56, // For primary actions
} as const;
