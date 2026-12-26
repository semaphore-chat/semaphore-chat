/**
 * Rules for the name in a community's custom invite link, shared by the
 * backend and the clients' forms, so the two agree on what the server will
 * accept. Names are lower case.
 *
 * The backend DTO keeps the pattern as a literal regex: the Swagger plugin
 * only publishes `pattern` for a literal.
 */
export const CUSTOM_LINK_MIN_LENGTH = 3;
export const CUSTOM_LINK_MAX_LENGTH = 32;
export const CUSTOM_LINK_PATTERN = /^[a-z0-9]+(-[a-z0-9]+)*$/;

export type CustomLinkProblem = "short" | "long" | "characters" | "hyphens";

/** The first thing wrong with a lower-case name, or null if it may be used. */
export function customLinkProblem(name: string): CustomLinkProblem | null {
  if (!/^[a-z0-9-]*$/.test(name)) return "characters";
  if (name.length < CUSTOM_LINK_MIN_LENGTH) return "short";
  if (name.length > CUSTOM_LINK_MAX_LENGTH) return "long";
  if (!CUSTOM_LINK_PATTERN.test(name)) return "hyphens";
  return null;
}
