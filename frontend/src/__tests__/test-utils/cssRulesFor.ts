/**
 * The text of every style rule that names one of the element's classes, `@media` and `@container` blocks included.
 * jsdom evaluates no queries and lays nothing out, so this is how a test sees what a narrow or wide box would get.
 */
export function cssRulesFor(element: Element): string {
  const classes = [...element.classList].map((name) => `.${name}`);
  return [...document.styleSheets]
    .flatMap((sheet) => [...sheet.cssRules])
    .map((rule) => rule.cssText)
    .filter((text) => classes.some((name) => new RegExp(`\\${name}(?![\\w-])`).test(text)))
    .join('\n');
}
