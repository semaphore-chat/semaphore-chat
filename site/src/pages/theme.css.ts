import type { APIRoute } from 'astro';
import { themeCss } from '../lib/theme';

export const GET: APIRoute = () => new Response(themeCss(), { headers: { 'Content-Type': 'text/css' } });
