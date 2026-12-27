import * as L from './links';

/** Each page's channel name, topic line, title and description. */
export const PAGES = {
  home: { href: L.HOME, channel: 'welcome', topic: 'a free, self-hosted alternative to Discord', title: 'Semaphore Chat: a free, self-hosted alternative to Discord', description: 'Chat, voice and screen sharing with nothing to unlock. A free, self-hosted alternative to Discord, with 4K 60 screen sharing and replay clips. Windows, Linux, Android and web.' },
  overview: { href: L.OVERVIEW, channel: 'overview', topic: 'what it’s for', title: 'Overview of Semaphore Chat, the self-hosted alternative to Discord', description: 'Replay clips, voice and screen sharing, chat, direct messages and roles, on a self-hosted alternative to Discord.' },
  replay: { href: L.REPLAY, channel: 'replay-clips', topic: '', title: 'Replay clips in Semaphore Chat, a self-hosted alternative to Discord', description: 'Take any part of the last ten minutes of your screen share and post it, on a self-hosted alternative to Discord.' },
  voice: { href: L.VOICE, channel: 'voice-and-screens', topic: '', title: 'Voice and screen sharing in Semaphore Chat, a Discord alternative', description: 'Voice rooms and screen sharing up to 4K 60, on a self-hosted alternative to Discord.' },
  chat: { href: L.CHAT, channel: 'chat', topic: '', title: 'Text chat in Semaphore Chat, a self-hosted alternative to Discord', description: 'Channels, threads, search and custom emoji, on a self-hosted alternative to Discord.' },
  dms: { href: L.DMS, channel: 'direct-messages', topic: '', title: 'Direct messages in Semaphore Chat, a self-hosted alternative to Discord', description: 'Direct messages, groups with calls and one inbox, on a self-hosted alternative to Discord.' },
  rules: { href: L.RULES, channel: 'your-rules', topic: '', title: 'Roles and moderation in Semaphore Chat, a Discord alternative', description: 'Roles, private channels, timeouts and a log, on a self-hosted alternative to Discord.' },
  looks: { href: L.LOOKS, channel: 'make-it-yours', topic: '', title: 'Colors and themes in Semaphore Chat, a Discord alternative', description: 'Choose your color, dark or light, on a self-hosted alternative to Discord.' },
  phone: { href: L.PHONE, channel: 'on-your-phone', topic: '', title: 'Semaphore Chat on phone and desktop, a Discord alternative', description: 'Apps for Android, Windows and Linux, and a web app, for a self-hosted alternative to Discord.' },
  why: { href: L.WHY, channel: 'why-leave', topic: 'your ID, the price, your own server', title: 'Why leave Discord: Semaphore Chat, a self-hosted alternative', description: 'Your government ID, the things Discord charges for, and what changes when a friend runs the server.' },
  download: { href: L.DOWNLOAD, channel: 'get-the-app', topic: 'version 0.18.0', title: 'Download Semaphore Chat for Windows, Linux and Android', description: 'Get the app for Semaphore Chat, a free, self-hosted alternative to Discord: Windows, Linux, Android, or any browser.' },
  install: { href: L.INSTALL, channel: 'install', topic: 'six steps with Docker Compose', title: 'Set up a Semaphore Chat server with Docker Compose', description: 'Run your own self-hosted alternative to Discord in six steps, with Docker Compose, Caddy and a domain name.' },
  credits: { href: L.CREDITS, channel: 'picture-credits', topic: 'who made what you see', title: 'Picture credits for the Semaphore Chat website', description: 'Who made the borrowed pictures on the website of Semaphore Chat, a self-hosted alternative to Discord.' },
  missing: { href: '/404', channel: 'not-found', topic: '', title: 'Page not found: Semaphore Chat', description: 'There is no page at this address on the website of Semaphore Chat.' },
} as const;
export type PageKey = keyof typeof PAGES;

export const START = [['home', 'hash'], ['overview', 'layout-grid'], ['download', 'download']] as const;
export const OWN = [['install', 'hard-drive'], ['why', 'hash']] as const;
// key, icon, heading, the one line on the overview
export const AREAS = [
  ['replay', 'clapperboard', 'Replay', 'Something happened? Take any part of the last ten minutes of your screen share.'],
  ['voice', 'volume-2', 'Voice and screens', 'Rooms you drop into, and screens at up to 4K 60 from the desktop app.'],
  ['chat', 'message-square', 'Chat', 'Channels, threads, search and your own emoji.'],
  ['dms', 'inbox', 'Direct messages', 'One person or a group of up to 20, calls and one inbox.'],
  ['rules', 'shield', 'Your rules', 'Separate communities, roles, private channels, timeouts and a log of who did what.'],
  ['looks', 'swatch-book', 'Make it yours', '33 themes or your own colors, changed only for you.'],
  ['phone', 'smartphone', 'Phone', 'An Android app with calls and notifications. A web app for iPhone.'],
] as const;
