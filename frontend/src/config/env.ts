/**
 * Environment configuration for frontend
 * Provides configurable URLs for API and WebSocket connections
 */

/**
 * Get the base API URL from environment variables or fallback to default
 */
export const getApiBaseUrl = (): string => {
  // Try to get from environment variable first
  const envUrl = import.meta.env.VITE_API_URL;

  if (envUrl) {
    return envUrl;
  }

  // Relative path (works with Vite proxy)
  return '/api';
};

/**
 * Get the WebSocket URL from environment variables or fallback to default
 */
export const getWebSocketUrl = (): string => {
  // Try to get from environment variable first
  const envUrl = import.meta.env.VITE_WS_URL;

  if (envUrl) {
    return envUrl;
  }

  // Current origin
  if (typeof window !== 'undefined' && window.location) {
    return window.location.origin;
  }

  return 'http://localhost:3000';
};

/**
 * Get the instance URL (origin) for building user-facing links (e.g. invite URLs).
 */
export const getInstanceUrl = (): string => {
  if (typeof window !== 'undefined' && window.location) {
    return window.location.origin;
  }

  return 'http://localhost:3000';
};

/**
 * Get full API endpoint URL
 * @param path - API endpoint path (e.g., '/auth/login')
 */
export const getApiUrl = (path: string): string => {
  const baseUrl = getApiBaseUrl();
  const cleanPath = path.startsWith('/') ? path : `/${path}`;
  return `${baseUrl}${cleanPath}`;
};
