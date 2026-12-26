// What the visitor chose (theme, light or dark, paused video, own colors), kept in localStorage.
import { $, site } from './dom';

export interface Look { base: string; accent: string; tint: number; shade: string }
export interface Choices { td?: string; tl?: string; light?: number | 'system'; still?: number; own: Partial<Record<'dark' | 'light', Look>> }

const KEY = 'semaphore-room';
let stored: Partial<Choices> = {};
try { stored = JSON.parse(localStorage.getItem(KEY) ?? '{}') ?? {}; } catch {}
export const choices: Choices = { ...stored, own: stored.own ?? {} };
export const save = () => { try { localStorage.setItem(KEY, JSON.stringify(choices)); } catch {} };
/** The page behind the islands takes the frame's color. */
export const background = () => document.documentElement.style.setProperty('--g', getComputedStyle(site).getPropertyValue('--frame'));
export const lightSwitch = () => $<HTMLInputElement>('#lt');
