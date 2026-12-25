import { Injectable, Logger } from '@nestjs/common';
import { ConfigService } from '@nestjs/config';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { ResourceType, User } from '@prisma/client';
import { randomBytes } from 'crypto';
import { mkdir, writeFile } from 'fs/promises';
import { join } from 'path';
import { DatabaseService } from '@/database/database.service';
import { FileUploadService } from '@/file-upload/file-upload.service';
import { removeUpload } from '@/file-upload/remove-upload.util';
import { matchesDeclaredMediaType } from '@/file-upload/validators/magic-bytes.util';
import { RoomEvents } from '@/rooms/room-subscription.events';
import { UserEntity } from '@/user/dto/user-response.dto';
import { createProviderFetch } from './provider-fetch';

export const PICTURE_TIMEOUT_MS = 5_000;
export const PICTURE_MAX_BYTES = 5 * 1024 * 1024;

const TYPES = {
  'image/png': 'png',
  'image/jpeg': 'jpg',
  'image/gif': 'gif',
  'image/webp': 'webp',
} as const;

/**
 * A new account's picture from the provider. The address is whatever the
 * provider (or the person, at the provider) wrote, so it is fetched more
 * strictly than the provider itself: public addresses or the provider's own
 * host, https, no redirects.
 */
@Injectable()
export class OidcPictureService {
  private readonly logger = new Logger(OidcPictureService.name);

  constructor(
    private readonly db: DatabaseService,
    private readonly files: FileUploadService,
    private readonly config: ConfigService,
    private readonly eventEmitter: EventEmitter2,
  ) {}

  /** Never rejects: a failure is logged, without the address. */
  async adopt(user: User, address: string, issuer: string): Promise<void> {
    try {
      const bytes = await this.fetch(address, new URL(issuer));
      await this.store(user, bytes);
    } catch (error) {
      this.logger.warn(
        `No picture from the provider for user ${user.id}: ${error instanceof Error ? error.message : String(error)}`,
      );
    }
  }

  private async fetch(address: string, issuer: URL): Promise<Buffer> {
    if (!URL.canParse(address)) throw new Error('Not an address');
    const target = new URL(address);
    const allowInsecure =
      this.config.get<string>('OIDC_ALLOW_INSECURE_HTTP') === 'true' &&
      target.host === issuer.host;
    const fetch = createProviderFetch({
      allowInsecure,
      // The provider's host and port, not another service beside it
      allowPrivateNetwork: () => target.host === issuer.host,
      timeoutMs: PICTURE_TIMEOUT_MS,
      maxBytes: PICTURE_MAX_BYTES,
    });
    const response = await fetch(target.href);
    if (response.status !== 200) {
      throw new Error(`The address answered ${response.status}`);
    }
    return Buffer.from(await response.arrayBuffer());
  }

  /** As an upload of the person's own, then theirs only if they have none. */
  private async store(user: User, bytes: Buffer): Promise<void> {
    // By content: what the other end calls it means nothing
    const type = (Object.keys(TYPES) as (keyof typeof TYPES)[]).find((mime) =>
      matchesDeclaredMediaType(bytes, mime),
    );
    if (!type) throw new Error('Not a PNG, JPEG, GIF or WebP image');

    const destination =
      this.config.get<string>('FILE_UPLOAD_DEST') || './uploads';
    const filename = randomBytes(16).toString('hex');
    const path = join(destination, filename);
    let fileId: string;
    try {
      await mkdir(destination, { recursive: true });
      await writeFile(path, bytes, { flag: 'wx' });
      const file = {
        path,
        destination,
        filename,
        originalname: `picture.${TYPES[type]}`,
        mimetype: type,
        size: bytes.length,
      } as Express.Multer.File;
      ({ id: fileId } = await this.files.uploadFile(
        file,
        { resourceType: ResourceType.USER_AVATAR, resourceId: user.id },
        new UserEntity(user),
      ));
    } catch (error) {
      await removeUpload(path);
      throw error;
    }

    // One statement: a picture chosen meanwhile is kept
    const { count } = await this.db.user.updateMany({
      where: { id: user.id, avatarUrl: null },
      data: { avatarUrl: fileId },
    });
    if (count === 0) {
      await this.files.remove(fileId, user.id);
      return;
    }
    const updated = await this.db.user.findUniqueOrThrow({
      where: { id: user.id },
    });
    this.eventEmitter.emit(RoomEvents.USER_PROFILE_UPDATED, {
      userId: user.id,
      displayName: updated.displayName,
      avatarUrl: updated.avatarUrl,
      bannerUrl: updated.bannerUrl,
      bio: updated.bio,
    });
  }
}
