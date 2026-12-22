/**
 * Overlaps two requests on purpose: the first call to `method` made for
 * `actorId` runs, then waits until released. Aimed at a step between a
 * service's read and its write, so another request can land in between.
 */
export function holdAfter(target: object, method: string, actorId: string) {
  type Method = (...args: unknown[]) => Promise<unknown>;
  const methods = target as Record<string, Method>;
  const original: Method = methods[method].bind(target) as Method;
  let release!: () => void;
  let arrived!: () => void;
  const released = new Promise<void>((resolve) => (release = resolve));
  const reached = new Promise<void>((resolve) => (arrived = resolve));
  let held = false;
  const spy = jest
    .spyOn(methods, method)
    .mockImplementation(async (...args: unknown[]) => {
      const result = await original(...args);
      const isActor = args.some(
        (a) => (a as { id?: string } | null)?.id === actorId,
      );
      if (!held && isActor) {
        held = true;
        arrived();
        await released;
      }
      return result;
    });
  return { reached, release, restore: () => spy.mockRestore() };
}
