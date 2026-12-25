export interface User {
  id: string;
  username: string;
  avatarUrl: string | null;
  bannerUrl?: string | null;
  lastSeen: Date | null;
  displayName: string | null;
  role: string;
  bio?: string | null;
  status?: string | null;
}

export interface Register {
  username: string;
  password: string;
  email: string;
  code: string;
}
