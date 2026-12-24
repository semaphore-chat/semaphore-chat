/**
 * Query keys for invalidation and cache lookups that name a server operation. The names come from the generated
 * client, so renaming a controller method fails the type-check instead of leaving a screen that never refreshes.
 * ESLint bans writing `_id` by hand anywhere else.
 */
import type * as generated from '../api-client/@tanstack/react-query.gen';

type Keys = keyof typeof generated;

/** A server operation with a query in the generated client. */
export type OperationName = {
  [K in Keys]: K extends `${infer Name}QueryKey` ? (Name extends `${string}Infinite` ? never : Name) : never;
}[Keys];

/** A server operation with a mutation in the generated client. */
export type MutationName = {
  [K in Keys]: K extends `${infer Name}Mutation` ? Name : never;
}[Keys];

/** Matches the cached queries of an operation: all of them, or those with these path parameters. */
export function byOperation(name: OperationName, params?: { path?: Record<string, unknown> }) {
  return [{ _id: name, ...params }];
}

/** The mutation key of an operation. The generated mutations have none, so set it where one is needed. */
export function byMutation(name: MutationName) {
  return [{ _id: name }];
}
