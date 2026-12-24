/**
 * Every REST route and socket event states who may call it: a permission action
 * (checked by RbacGuard), @CheckedElsewhere with a reason, or @Public().
 */
import 'reflect-metadata';
import { readdirSync, readFileSync } from 'fs';
import { join } from 'path';
import {
  GUARDS_METADATA,
  METHOD_METADATA,
  PATH_METADATA,
} from '@nestjs/common/constants';
import {
  GATEWAY_METADATA,
  MESSAGE_MAPPING_METADATA,
} from '@nestjs/websockets/constants';
import { CHECKED_ELSEWHERE_KEY } from './checked-elsewhere.decorator';
import { IS_PUBLIC_KEY } from './public.decorator';
import { RBAC_ACTION_KEY, RBAC_ANY_ACTION_KEY } from './rbac-action.decorator';
import { RbacGuard } from './rbac.guard';
import {
  RBAC_RESOURCE_KEY,
  RbacResourceOptions,
  RbacResourceType,
  ResourceIdSource,
} from './rbac-resource.decorator';

type Class = { name: string; prototype: object };
type Method = (...args: unknown[]) => unknown;

interface Handler {
  name: string;
  cls: Class;
  method: Method;
}

const SRC = join(__dirname, '..');

const sourceFiles = readdirSync(SRC, { recursive: true, encoding: 'utf8' })
  .filter((file) => file.endsWith('.ts') && !file.endsWith('.spec.ts'))
  .filter((file) =>
    /^@(Controller|WebSocketGateway)\(/m.test(
      readFileSync(join(SRC, file), 'utf8'),
    ),
  );

/** The controller and gateway classes a file exports. */
function classesIn(file: string): Class[] {
  // eslint-disable-next-line @typescript-eslint/no-require-imports
  const exported = require(join(SRC, file)) as Record<string, unknown>;
  return Object.values(exported).filter(
    (value): value is Class =>
      typeof value === 'function' &&
      (Reflect.hasMetadata(PATH_METADATA, value) ||
        Reflect.hasMetadata(GATEWAY_METADATA, value)),
  );
}

function handlersIn(file: string): Handler[] {
  return classesIn(file).flatMap((cls) => {
    const found: Handler[] = [];
    for (
      let proto = cls.prototype;
      proto !== Object.prototype;
      proto = Object.getPrototypeOf(proto) as object
    ) {
      for (const key of Object.getOwnPropertyNames(proto)) {
        const method = Object.getOwnPropertyDescriptor(proto, key)
          ?.value as unknown;
        if (
          typeof method === 'function' &&
          (Reflect.hasMetadata(METHOD_METADATA, method) ||
            Reflect.hasMetadata(MESSAGE_MAPPING_METADATA, method))
        ) {
          found.push({
            name: `${cls.name}.${key}`,
            cls,
            method: method as Method,
          });
        }
      }
    }
    return found;
  });
}

const meta = <T>(key: string, target: object) =>
  Reflect.getMetadata(key, target) as T | undefined;

const declaresAction = ({ cls, method }: Handler) =>
  [RBAC_ACTION_KEY, RBAC_ANY_ACTION_KEY].some(
    (key) =>
      (meta<string[]>(key, method) ?? meta<string[]>(key, cls) ?? []).length >
      0,
  );

/** Whether RbacGuard can tell what a declared action is checked against. */
const namesItsResource = ({ cls, method }: Handler) => {
  const resource =
    meta<RbacResourceOptions>(RBAC_RESOURCE_KEY, method) ??
    meta<RbacResourceOptions>(RBAC_RESOURCE_KEY, cls);
  if (!resource) return false;
  if (resource.type === RbacResourceType.INSTANCE) return true;
  // A text payload is the id itself
  if (resource.source === ResourceIdSource.TEXT_PAYLOAD) return true;
  return !!resource.idKey && !!resource.source;
};

describe('who may call each handler', () => {
  const handlers = sourceFiles.flatMap(handlersIn);

  it('finds the handlers', () => {
    expect(handlers.length).toBeGreaterThan(250);
  });

  it('can see the class in every controller and gateway file', () => {
    const hidden = sourceFiles.filter((file) => classesIn(file).length === 0);

    expect(hidden).toEqual([]);
  });

  it('names the resource of every declared action', () => {
    const unnamed = handlers.filter(
      (h) => declaresAction(h) && !namesItsResource(h),
    );

    expect(unnamed.map((h) => h.name)).toEqual([]);
  });

  it('is stated on every one', () => {
    const silent = handlers.filter(
      (h) =>
        !declaresAction(h) &&
        !meta<string>(CHECKED_ELSEWHERE_KEY, h.method)?.trim() &&
        !meta(IS_PUBLIC_KEY, h.method) &&
        !meta(IS_PUBLIC_KEY, h.cls),
    );

    expect(silent.map((h) => h.name)).toEqual([]);
  });

  it('runs RbacGuard wherever an action is declared', () => {
    const unguarded = handlers.filter(
      (h) =>
        declaresAction(h) &&
        ![
          ...(meta<unknown[]>(GUARDS_METADATA, h.cls) ?? []),
          ...(meta<unknown[]>(GUARDS_METADATA, h.method) ?? []),
        ].includes(RbacGuard),
    );

    expect(unguarded.map((h) => h.name)).toEqual([]);
  });
});
