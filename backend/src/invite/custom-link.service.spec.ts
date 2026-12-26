import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { ConflictException, NotFoundException } from '@nestjs/common';
import { InstanceRole, RegistrationMode } from '@prisma/client';
import { customLinkProblem, ErrorCode } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { InstanceService } from '@/instance/instance.service';
import { createMockDatabase } from '@/test-utils';
import { CustomLinkService } from './custom-link.service';

describe('customLinkProblem', () => {
  it.each([
    ['ab', 'short'],
    ['abc', null],
    ['a'.repeat(32), null],
    ['a'.repeat(33), 'long'],
    ['a-b', null],
    ['-ab', 'hyphens'],
    ['ab-', 'hyphens'],
    ['a--b', 'hyphens'],
    ['café', 'characters'],
    ['a_b', 'characters'],
    ['a b', 'characters'],
    ['a.b', 'characters'],
    ['Abc', 'characters'],
    ['é', 'characters'],
  ])('%s -> %s', (name, problem) => {
    expect(customLinkProblem(name)).toBe(problem);
  });
});

describe('CustomLinkService', () => {
  let service: CustomLinkService;
  let instance: Mocked<InstanceService>;
  let db: ReturnType<typeof createMockDatabase>;

  const link = { communityId: 'c1', name: 'our-name', uses: 2 };
  const owner = { id: 'o1', role: InstanceRole.OWNER };
  const prismaError = (code: string) =>
    Object.assign(new Error(code), { code });

  beforeEach(async () => {
    db = createMockDatabase();
    const { unit, unitRef } = await TestBed.solitary(CustomLinkService)
      .mock(DatabaseService)
      .final(db)
      .compile();
    service = unit;
    instance = unitRef.get(InstanceService);
    instance.getSettings.mockResolvedValue({
      registrationMode: RegistrationMode.INVITE_ONLY,
    } as never);
    db.instanceInvite.findFirst.mockResolvedValue(null);
    // The community's row, locked by a save
    db.$queryRaw.mockResolvedValue([{ id: 'c1' }]);
  });

  describe('get', () => {
    it('answers a null name and no uses when off', async () => {
      db.community.findUnique.mockResolvedValue({ customLink: null });
      await expect(service.get('c1')).resolves.toEqual({
        communityId: 'c1',
        name: null,
        uses: 0,
        allowsSignUp: false,
      });
    });

    it('allows sign up only on an open server', async () => {
      db.community.findUnique.mockResolvedValue({ customLink: link });
      instance.getSettings.mockResolvedValue({
        registrationMode: RegistrationMode.OPEN,
      } as never);
      await expect(service.get('c1')).resolves.toMatchObject({
        name: 'our-name',
        uses: 2,
        allowsSignUp: true,
      });
    });

    it('404s for a community that does not exist', async () => {
      db.community.findUnique.mockResolvedValue(null);
      await expect(service.get('c1')).rejects.toThrow(NotFoundException);
    });
  });

  describe('set', () => {
    it('refuses a reserved name without writing', async () => {
      await expect(service.set(owner, 'c1', 'admin')).rejects.toBeInstanceOf(
        ConflictException,
      );
      expect(db.communityCustomLink.upsert).not.toHaveBeenCalled();
    });

    it('refuses a name that is an invite code', async () => {
      db.instanceInvite.findFirst.mockResolvedValue({ id: 'i1' });
      await expect(service.set(owner, 'c1', 'our-name')).rejects.toBeInstanceOf(
        ConflictException,
      );
      expect(db.communityCustomLink.upsert).not.toHaveBeenCalled();
    });

    it('answers what it saved', async () => {
      db.communityCustomLink.upsert.mockResolvedValue(link);
      await expect(service.set(owner, 'c1', 'our-name')).resolves.toMatchObject(
        {
          name: 'our-name',
          uses: 2,
        },
      );
    });

    it('says taken when another community has the name', async () => {
      db.communityCustomLink.upsert.mockRejectedValue(prismaError('P2002'));
      db.communityCustomLink.findUnique.mockResolvedValue({
        ...link,
        communityId: 'c2',
      });
      await expect(service.set(owner, 'c1', 'our-name')).rejects.toMatchObject({
        response: { errorCode: ErrorCode.CUSTOM_LINK_TAKEN },
      });
    });

    it('answers as saved when its own other save took the name', async () => {
      db.communityCustomLink.upsert.mockRejectedValue(prismaError('P2002'));
      db.communityCustomLink.findUnique.mockResolvedValue(link);
      await expect(service.set(owner, 'c1', 'our-name')).resolves.toMatchObject(
        {
          name: 'our-name',
        },
      );
    });

    it('404s when the community is gone', async () => {
      db.communityCustomLink.upsert.mockRejectedValue(prismaError('P2003'));
      await expect(service.set(owner, 'c1', 'our-name')).rejects.toThrow(
        NotFoundException,
      );
    });

    it('passes on any other failure', async () => {
      db.communityCustomLink.upsert.mockRejectedValue(prismaError('P1001'));
      await expect(service.set(owner, 'c1', 'our-name')).rejects.toThrow(
        'P1001',
      );
    });
  });

  describe('findByName', () => {
    it('looks up the trimmed, lower-case name', async () => {
      db.communityCustomLink.findUnique.mockResolvedValue(link);
      await expect(service.findByName(' Our-Name ')).resolves.toEqual(link);
      expect(db.communityCustomLink.findUnique).toHaveBeenCalledWith({
        where: { name: 'our-name' },
      });
    });

    it('does not query for what cannot be a name', async () => {
      await expect(service.findByName('Ab_c')).resolves.toBeNull();
      expect(db.communityCustomLink.findUnique).not.toHaveBeenCalled();
    });
  });

  describe('countJoin', () => {
    it.each([
      [1, true],
      [0, false],
    ])('with %i row(s) updated answers %s', async (count, counted) => {
      db.communityCustomLink.updateMany.mockResolvedValue({ count });
      await expect(service.countJoin(db as never, link)).resolves.toBe(counted);
      expect(db.communityCustomLink.updateMany).toHaveBeenCalledWith({
        where: { communityId: 'c1', name: 'our-name' },
        data: { uses: { increment: 1 } },
      });
    });
  });
});
