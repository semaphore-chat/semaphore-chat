export const site = document.querySelector<HTMLElement>('.site')!;
export const $ = <T extends Element = HTMLElement>(q: string, root: ParentNode = site) => root.querySelector<T>(q) as T;
export const $$ = <T extends Element = HTMLElement>(q: string, root: ParentNode = site) => [...root.querySelectorAll<T>(q)];
