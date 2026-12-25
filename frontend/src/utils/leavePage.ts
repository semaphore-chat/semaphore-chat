/** Leaves the app for another page (the sign-in provider, or the server's own address). A seam for tests. */
export function leavePage(url: string): void {
  window.location.assign(url);
}
