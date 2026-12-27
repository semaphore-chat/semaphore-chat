import { BadRequestException } from '@nestjs/common';
import { ErrorCode } from '@semaphore-chat/shared';
import type { AuthenticatedRequest } from '@/types';
import { E2eeRecordsController } from './e2ee-records.controller';
import type { DmEncryptionDto } from './e2ee-records.dto';
import { E2eeRecordsService } from './e2ee-records.service';

const USER_ID = '11111111-1111-4111-8111-111111111111';
const DM_ID = '44444444-4444-4444-8444-444444444444';
const SESSION_ID = '66666666-6666-4666-8666-666666666666';

describe('E2eeRecordsController', () => {
  let service: { getRecords: jest.Mock; postRecords: jest.Mock };
  let controller: E2eeRecordsController;
  // Just the authenticated caller the controller reads.
  const request = { user: { id: USER_ID } } as unknown as AuthenticatedRequest;

  beforeEach(() => {
    service = {
      getRecords: jest.fn(),
      postRecords: jest.fn(),
    };
    controller = new E2eeRecordsController(
      service as unknown as E2eeRecordsService,
    );
  });

  it('reads the records of the caller for the DM', async () => {
    const dto: DmEncryptionDto = {
      records: ['record-1'],
      times: ['2026-01-02T03:04:05.006Z'],
    };
    service.getRecords.mockResolvedValue(dto);

    await expect(controller.getRecords(request, DM_ID)).resolves.toBe(dto);
    expect(service.getRecords).toHaveBeenCalledWith(USER_ID, DM_ID);
  });

  it('refuses a write from a session it cannot name, writing nothing', async () => {
    const error = await controller
      .postRecords(request, undefined, DM_ID, { records: ['record-1'] })
      .catch((caught) => caught);

    expect(error).toBeInstanceOf(BadRequestException);
    expect(error.getResponse()).toMatchObject({
      errorCode: ErrorCode.CURRENT_SESSION_UNKNOWN,
    });
    expect(service.postRecords).not.toHaveBeenCalled();
  });

  it('writes the records for the caller session and DM', async () => {
    const dto: DmEncryptionDto = {
      records: ['record-1', 'record-2'],
      times: ['2026-01-02T03:04:05.006Z', '2026-01-02T03:04:05.007Z'],
    };
    service.postRecords.mockResolvedValue(dto);

    await expect(
      controller.postRecords(request, SESSION_ID, DM_ID, {
        records: ['record-1', 'record-2'],
      }),
    ).resolves.toBe(dto);
    expect(service.postRecords).toHaveBeenCalledWith(
      USER_ID,
      SESSION_ID,
      DM_ID,
      ['record-1', 'record-2'],
    );
  });
});
