import { validate, type ValidationError } from 'class-validator';
import { plainToInstance } from 'class-transformer';
import { CreateUserDto } from '@/user/dto/create-user.dto';
import {
  PASSWORD_MAX_LENGTH_MESSAGE,
  PASSWORD_MIN_LENGTH_MESSAGE,
  USERNAME_MAX_LENGTH_MESSAGE,
  USERNAME_MIN_LENGTH_MESSAGE,
  USERNAME_PATTERN_MESSAGE,
} from './credential-rules.constant';

/**
 * The rules live in `@semaphore-chat/shared` so the clients' forms use the
 * same numbers. These assert their effect on the registration DTO, which is
 * where the server enforces them.
 */
async function errorsFor(
  partial: Partial<CreateUserDto>,
): Promise<ValidationError[]> {
  const dto = plainToInstance(CreateUserDto, {
    username: 'alice',
    password: 'password',
    ...partial,
  });
  return validate(dto);
}

function messagesOf(errors: ValidationError[]): string[] {
  return errors.flatMap((error) => Object.values(error.constraints ?? {}));
}

describe('the shared credential rules in CreateUserDto', () => {
  it('accepts the shortest username and password', async () => {
    expect(
      await errorsFor({ username: 'ab', password: '12345678' }),
    ).toHaveLength(0);
  });

  it('accepts the longest username and password', async () => {
    expect(
      await errorsFor({ username: 'a'.repeat(32), password: 'a'.repeat(128) }),
    ).toHaveLength(0);
  });

  it('accepts letters, numbers, underscores and hyphens', async () => {
    expect(await errorsFor({ username: 'User_name-1' })).toHaveLength(0);
  });

  it('rejects a username shorter than the minimum', async () => {
    expect(messagesOf(await errorsFor({ username: 'a' }))).toContain(
      USERNAME_MIN_LENGTH_MESSAGE,
    );
  });

  it('rejects a username longer than the maximum', async () => {
    expect(messagesOf(await errorsFor({ username: 'a'.repeat(33) }))).toContain(
      USERNAME_MAX_LENGTH_MESSAGE,
    );
  });

  it('rejects a username outside the pattern', async () => {
    expect(messagesOf(await errorsFor({ username: 'not a name' }))).toContain(
      USERNAME_PATTERN_MESSAGE,
    );
  });

  it('rejects a password shorter than the minimum', async () => {
    expect(messagesOf(await errorsFor({ password: '1234567' }))).toContain(
      PASSWORD_MIN_LENGTH_MESSAGE,
    );
  });

  it('rejects a password longer than the maximum', async () => {
    expect(
      messagesOf(await errorsFor({ password: 'a'.repeat(129) })),
    ).toContain(PASSWORD_MAX_LENGTH_MESSAGE);
  });
});
