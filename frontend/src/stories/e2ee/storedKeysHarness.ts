/** What the browser test drives: keys through a real IndexedDB. */
export interface StoredKeysHarness {
  canCloneSealKey(): Promise<boolean>;
  /** Make and store keys, and seal a sending key to them. */
  make(form: 'key' | 'wrapped' | null): Promise<{ form: string; sealed: string }>;
  /** Load the stored keys, open the seal, sign, and try every export. */
  use(sealed: string): Promise<{
    opened: boolean;
    signed: boolean;
    exports: string[];
  }>;
}

declare global {
  interface Window {
    storedKeys?: StoredKeysHarness;
  }
}
