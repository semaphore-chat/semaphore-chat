import type { APIRoute } from 'astro';

// Private until launch: crawling is allowed so search engines read the noindex.
export const GET: APIRoute = ({ site }) =>
  new Response(
    process.env.SITE_PUBLIC === '1'
      ? `# Search engines and AI crawlers are welcome.\nUser-agent: *\nAllow: /\n\nSitemap: ${new URL('/sitemap-index.xml', site)}\n`
      : '# The site is not public yet. Every page asks search engines not to index it.\nUser-agent: *\nAllow: /\n',
  );
