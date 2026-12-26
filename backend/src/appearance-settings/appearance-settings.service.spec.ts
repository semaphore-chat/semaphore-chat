import { TestBed } from '@suites/unit';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { REPLAY_VOICE_SETTING_CHANGED } from '@/common/events/replay-voice.events';
import type { Mocked } from '@suites/doubles.jest';
import { Prisma, type UserAppearanceSettings } from '@prisma/client';
import { namedThemes, nearestAccent } from '@semaphore-chat/shared';
import type { UpdateAppearanceSettingsDto } from './dto/update-appearance-settings.dto';
import { AppearanceSettingsService } from './appearance-settings.service';
import { DatabaseService } from '@/database/database.service';

type UpsertArgs = {
  where: { userId: string };
  create: Record<string, unknown>;
  update: Record<string, unknown>;
};

/** The transaction client the service's interactive `$transaction` gets. */
type TransactionClient = {
  $executeRaw: jest.Mock;
  userAppearanceSettings: {
    findUnique: jest.Mock;
    upsert: jest.Mock<Promise<UserAppearanceSettings>, [UpsertArgs]>;
  };
};

describe('AppearanceSettingsService', () => {
  let service: AppearanceSettingsService;
  let databaseService: Mocked<DatabaseService>;
  let eventEmitter: Mocked<EventEmitter2>;
  let upsert: jest.Mock<Promise<UserAppearanceSettings>, [UpsertArgs]>;
  let findUnique: jest.Mock;
  let transactionClient: TransactionClient;

  const mockSettings: UserAppearanceSettings = {
    id: 'settings-1',
    userId: 'user-1',
    themeMode: 'dark',
    accentColor: 'blue',
    intensity: 'minimal',
    baseColor: '#3b82f6',
    matchSystem: false,
    loadRemoteContent: true,
    keepVoiceOutOfReplays: false,
    darkTheme: null,
    lightTheme: null,
    customDark: null,
    customLight: null,
    createdAt: new Date(),
    updatedAt: new Date(),
  };

  const defaultCreate = {
    userId: 'user-1',
    baseColor: '#8e75ff',
    accentColor: 'purple',
    matchSystem: false,
    loadRemoteContent: true,
  };

  beforeEach(async () => {
    const { unit, unitRef } = await TestBed.solitary(
      AppearanceSettingsService,
    ).compile();

    service = unit;
    databaseService = unitRef.get(DatabaseService);
    eventEmitter = unitRef.get(EventEmitter2);

    upsert = jest.fn();
    findUnique = jest.fn().mockResolvedValue(null);
    transactionClient = {
      $executeRaw: jest.fn(),
      userAppearanceSettings: { findUnique, upsert },
    };
    // The service calls `upsert` directly for reads and inside an interactive
    // `$transaction` for writes; replace the generated Prisma delegate with
    // this mock so its calls (and their payloads) can be asserted.
    const delegate = databaseService as unknown as {
      userAppearanceSettings: TransactionClient['userAppearanceSettings'];
      $transaction: (
        callback: (tx: TransactionClient) => Promise<UserAppearanceSettings>,
      ) => Promise<UserAppearanceSettings>;
    };
    delegate.userAppearanceSettings = transactionClient.userAppearanceSettings;
    delegate.$transaction = (callback) => callback(transactionClient);
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  it('should be defined', () => {
    expect(service).toBeDefined();
  });

  describe('getUserSettings', () => {
    it('creates a new row with the violet base, purple accent, and match system off', async () => {
      upsert.mockResolvedValue(mockSettings);

      const result = await service.getUserSettings('user-1');

      expect(result).toEqual({
        ...mockSettings,
        customBaseColor: '#3b82f6',
        customIntensity: 'minimal',
      });
      expect(upsert).toHaveBeenCalledWith({
        where: { userId: 'user-1' },
        create: defaultCreate,
        update: {},
      });
    });

    it('passes the correct userId to upsert', async () => {
      upsert.mockResolvedValue(mockSettings);

      await service.getUserSettings('user-42');

      expect(upsert).toHaveBeenCalledWith({
        where: { userId: 'user-42' },
        create: { ...defaultCreate, userId: 'user-42' },
        update: {},
      });
    });
  });

  describe('updateUserSettings', () => {
    it('upserts with the provided DTO when neither colour is sent', async () => {
      upsert.mockResolvedValue({ ...mockSettings, themeMode: 'light' });

      const result = await service.updateUserSettings('user-1', {
        themeMode: 'light',
      });

      expect(upsert).toHaveBeenCalledWith({
        where: { userId: 'user-1' },
        create: { userId: 'user-1', themeMode: 'light' },
        update: { themeMode: 'light' },
      });
      expect(result.themeMode).toBe('light');
    });

    it('passes the boolean flags through unchanged', async () => {
      upsert.mockResolvedValue(mockSettings);

      const dto = { matchSystem: true, loadRemoteContent: false };
      await service.updateUserSettings('user-1', dto);

      expect(upsert).toHaveBeenCalledWith({
        where: { userId: 'user-1' },
        create: { userId: 'user-1', ...dto },
        update: dto,
      });
    });

    it('a baseColor sets accentColor to its nearest accent', async () => {
      upsert.mockResolvedValue(mockSettings);

      await service.updateUserSettings('user-1', { baseColor: '#0d9488' });

      expect(upsert).toHaveBeenCalledWith({
        where: { userId: 'user-1' },
        create: {
          userId: 'user-1',
          baseColor: '#0d9488',
          accentColor: 'teal',
        },
        update: { baseColor: '#0d9488', accentColor: 'teal' },
      });
    });

    it('nearestAccent resolves a violet base to purple', async () => {
      upsert.mockResolvedValue(mockSettings);

      await service.updateUserSettings('user-1', { baseColor: '#8e75ff' });

      expect(upsert).toHaveBeenCalledWith({
        where: { userId: 'user-1' },
        create: {
          userId: 'user-1',
          baseColor: '#8e75ff',
          accentColor: 'purple',
        },
        update: { baseColor: '#8e75ff', accentColor: 'purple' },
      });
    });

    it('baseColor wins over an accentColor in the same request', async () => {
      upsert.mockResolvedValue(mockSettings);

      await service.updateUserSettings('user-1', {
        baseColor: '#8b5cf6',
        accentColor: 'red',
      });

      expect(upsert).toHaveBeenCalledWith({
        where: { userId: 'user-1' },
        create: {
          userId: 'user-1',
          baseColor: '#8b5cf6',
          accentColor: 'purple',
        },
        update: { baseColor: '#8b5cf6', accentColor: 'purple' },
      });
    });

    it('an accentColor alone sets baseColor to that accent primary when no row exists yet', async () => {
      findUnique.mockResolvedValue(null);
      upsert.mockResolvedValue(mockSettings);

      await service.updateUserSettings('user-1', { accentColor: 'slate' });

      expect(upsert).toHaveBeenCalledWith({
        where: { userId: 'user-1' },
        create: {
          userId: 'user-1',
          accentColor: 'slate',
          baseColor: '#64748b',
        },
        update: { accentColor: 'slate', baseColor: '#64748b' },
      });
    });

    it('keeps a custom baseColor when an old client repeats the stored accent', async () => {
      // The stored base is '#123456', whose nearest accent is slate: an old
      // client that echoes all three fields while changing mode or intensity
      // must not reset the user's custom colour.
      findUnique.mockResolvedValue({ ...mockSettings, accentColor: 'slate' });
      upsert.mockResolvedValue(mockSettings);

      await service.updateUserSettings('user-1', {
        themeMode: 'light',
        accentColor: 'slate',
        intensity: 'minimal',
      });

      expect(findUnique).toHaveBeenCalledWith({
        where: { userId: 'user-1' },
      });
      expect(upsert).toHaveBeenCalledWith({
        where: { userId: 'user-1' },
        create: {
          userId: 'user-1',
          themeMode: 'light',
          accentColor: 'slate',
          intensity: 'minimal',
        },
        update: {
          themeMode: 'light',
          accentColor: 'slate',
          intensity: 'minimal',
        },
      });
    });

    it('derives baseColor from the new accent when the accent changes', async () => {
      findUnique.mockResolvedValue({ ...mockSettings, accentColor: 'slate' });
      upsert.mockResolvedValue(mockSettings);

      await service.updateUserSettings('user-1', { accentColor: 'rose' });

      expect(upsert).toHaveBeenCalledWith({
        where: { userId: 'user-1' },
        create: { userId: 'user-1', accentColor: 'rose', baseColor: '#f43f5e' },
        update: { accentColor: 'rose', baseColor: '#f43f5e' },
      });
    });

    it('leaves both colour fields unchanged when neither is sent', async () => {
      upsert.mockResolvedValue(mockSettings);

      await service.updateUserSettings('user-1', {
        themeMode: 'dark',
        intensity: 'vibrant',
      });

      expect(upsert).toHaveBeenCalledWith({
        where: { userId: 'user-1' },
        create: {
          userId: 'user-1',
          themeMode: 'dark',
          intensity: 'vibrant',
        },
        update: { themeMode: 'dark', intensity: 'vibrant' },
      });
    });
  });

  describe('keep my voice out of replays', () => {
    it.each([true, false])(
      'stores %s and says it changed',
      async (keepVoiceOutOfReplays) => {
        upsert.mockResolvedValue({ ...mockSettings, keepVoiceOutOfReplays });

        const result = await service.updateUserSettings('user-1', {
          keepVoiceOutOfReplays,
        });

        expect(result.keepVoiceOutOfReplays).toBe(keepVoiceOutOfReplays);
        expect(upsert.mock.calls[0][0].update).toEqual({
          keepVoiceOutOfReplays,
        });
        expect(eventEmitter.emit).toHaveBeenCalledWith(
          REPLAY_VOICE_SETTING_CHANGED,
          { userId: 'user-1' },
        );
      },
    );

    it('says nothing when other settings are saved', async () => {
      upsert.mockResolvedValue(mockSettings);
      await service.updateUserSettings('user-1', { themeMode: 'light' });
      expect(eventEmitter.emit).not.toHaveBeenCalled();
    });
  });

  describe('themes', () => {
    const look = {
      base: '#101010',
      accent: '#ff8800',
      tint: 4,
      shade: 'deep',
    };
    const row = (
      overrides: Partial<UserAppearanceSettings> = {},
    ): UserAppearanceSettings => ({
      ...mockSettings,
      darkTheme: 'midnight',
      lightTheme: 'fresh-paint',
      ...overrides,
    });
    const theme = (id: string) => {
      const found = namedThemes.find((t) => t.id === id);
      if (!found) throw new Error(`no theme ${id}`);
      return found.older;
    };
    const written = () => upsert.mock.calls[0][0].update;
    const patch = async (
      stored: UserAppearanceSettings,
      dto: UpdateAppearanceSettingsDto,
    ) => {
      findUnique.mockResolvedValue(stored);
      upsert.mockResolvedValue(stored);
      await service.updateUserSettings('user-1', dto);
      return written();
    };
    const get = async (stored: UserAppearanceSettings) => {
      upsert.mockResolvedValue(stored);
      return service.getUserSettings('user-1');
    };
    const cleared = {
      darkTheme: null,
      lightTheme: null,
      customDark: Prisma.DbNull,
      customLight: Prisma.DbNull,
    };

    it('locks the user before reading the row', async () => {
      await patch(row(), { matchSystem: true });
      expect(
        transactionClient.$executeRaw.mock.invocationCallOrder[0],
      ).toBeLessThan(findUnique.mock.invocationCallOrder[0]);
    });

    describe('what an older app is served', () => {
      it.each([
        ['dark', 'midnight'],
        ['light', 'fresh-paint'],
      ])('the %s theme in that mode', async (themeMode, id) => {
        const result = await get(row({ themeMode }));
        expect(result).toMatchObject({
          baseColor: theme(id).baseColor,
          intensity: theme(id).intensity,
          accentColor: nearestAccent(theme(id).baseColor),
          customBaseColor: '#3b82f6',
          customIntensity: 'minimal',
          darkTheme: 'midnight',
          lightTheme: 'fresh-paint',
        });
      });

      it.each([
        [1, 'minimal'],
        [1.75, 'minimal'],
        [1.8, 'balanced'],
        [3.75, 'balanced'],
        [4, 'vibrant'],
        [6, 'vibrant'],
      ])('a custom look of tint %s as %s', async (tint, intensity) => {
        const result = await get(
          row({ darkTheme: null, customDark: { ...look, tint } }),
        );
        expect(result).toMatchObject({
          baseColor: '#101010',
          accentColor: nearestAccent('#101010'),
          intensity,
          customDark: { ...look, tint },
        });
      });

      it.each([
        ['an unknown theme', { darkTheme: 'from-the-future' }],
        ['no theme or look', { darkTheme: null }],
        ['only the other mode set', { darkTheme: null, customLight: look }],
      ])('the stored colors for %s', async (_, overrides) => {
        expect(await get(row(overrides))).toMatchObject({
          baseColor: '#3b82f6',
          accentColor: 'blue',
          intensity: 'minimal',
        });
      });
    });

    describe('an app that knows themes', () => {
      it.each([[{ darkTheme: null }], [{ lightTheme: 'from-the-future' }]])(
        'writes what it sent: %j',
        async (dto) => {
          expect(await patch(row(), dto)).toEqual(dto);
        },
      );

      it('stores custom looks, and clears one with null', async () => {
        expect(
          await patch(row(), { customDark: look, customLight: null }),
        ).toEqual({ customDark: look, customLight: Prisma.DbNull });
      });

      it('writes customBaseColor and customIntensity to the own color columns', async () => {
        expect(
          await patch(row(), {
            customBaseColor: '#0d9488',
            customIntensity: 'vibrant',
          }),
        ).toEqual({
          baseColor: '#0d9488',
          accentColor: 'teal',
          intensity: 'vibrant',
        });
      });

      it('takes a baseColor beside a theme as the own color', async () => {
        const served = theme('midnight');
        expect(
          await patch(row(), {
            darkTheme: 'midnight',
            baseColor: served.baseColor,
            intensity: 'balanced',
          }),
        ).toEqual({
          darkTheme: 'midnight',
          baseColor: served.baseColor,
          accentColor: nearestAccent(served.baseColor),
          intensity: 'balanced',
        });
      });
    });

    describe('an older app', () => {
      const served = theme('midnight');
      const echo = {
        baseColor: served.baseColor,
        accentColor: nearestAccent(served.baseColor),
        intensity: served.intensity,
      } as const;

      it.each([
        ['the mode only', { themeMode: 'light' }],
        ['every color echoed', { themeMode: 'light', ...echo }],
        ['the intensity echoed', { intensity: served.intensity }],
      ])('changes no color with %s', async (_, dto) => {
        expect(await patch(row(), dto)).toEqual(
          'themeMode' in dto ? { themeMode: 'light' } : {},
        );
      });

      it('changes no color with the other mode echoed after a switch', async () => {
        const light = theme('fresh-paint');
        expect(
          await patch(row(), {
            themeMode: 'light',
            accentColor: nearestAccent(light.baseColor),
            intensity: light.intensity,
          }),
        ).toEqual({ themeMode: 'light' });
      });

      it('takes a lone accent as a pick, even the served one', async () => {
        const accentColor = echo.accentColor as 'blue';
        expect(await patch(row(), { accentColor })).toMatchObject({
          ...cleared,
          accentColor,
        });
      });

      it('that picks a base color ends every theme, keeping the served intensity', async () => {
        expect(
          await patch(row({ customDark: look }), { baseColor: '#0d9488' }),
        ).toEqual({
          ...cleared,
          baseColor: '#0d9488',
          accentColor: 'teal',
          intensity: served.intensity,
        });
      });

      it('that picks an intensity keeps the served color', async () => {
        expect(await patch(row(), { ...echo, intensity: 'minimal' })).toEqual({
          ...cleared,
          baseColor: served.baseColor,
          accentColor: nearestAccent(served.baseColor),
          intensity: 'minimal',
        });
      });

      it('that picks an accent gets its primary', async () => {
        expect(await patch(row(), { accentColor: 'rose' })).toEqual({
          ...cleared,
          baseColor: '#f43f5e',
          accentColor: 'rose',
          intensity: served.intensity,
        });
      });

      it('ends custom looks too, with no theme set', async () => {
        const stored = row({
          darkTheme: null,
          lightTheme: null,
          customDark: look,
        });
        expect(await patch(stored, { baseColor: '#0d9488' })).toMatchObject(
          cleared,
        );
      });
    });
  });
});
