import type { APIRoute } from 'astro';

// Private until launch: everything is blocked unless the build sets SITE_PUBLIC=1.
export const GET: APIRoute = ({ site }) =>
  new Response(
    process.env.SITE_PUBLIC === '1'
      ? `# Search engines and AI crawlers are welcome.\nUser-agent: *\nAllow: /\n\nSitemap: ${new URL('/sitemap-index.xml', site)}\n`
      : '# The site is not public yet.\nUser-agent: *\nDisallow: /\n',
  );
