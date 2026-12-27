import {
  ForbiddenException,
  Injectable,
  Logger,
  NotFoundException,
} from '@nestjs/common';
import { DatabaseService } from '@/database/database.service';
import { IFileAccessStrategy } from './file-access-strategy.interface';

/**
 * An encrypted attachment of a sealed DM message: its poster and the DM's
 * members may read it, nobody else. The file is only reachable once attached
 * to that message.
 */
@Injectable()
export class EncryptedAttachmentStrategy implements IFileAccessStrategy {
  private readonly logger = new Logger(EncryptedAttachmentStrategy.name);

  constructor(private readonly databaseService: DatabaseService) {}

  async checkAccess(
    userId: string,
    messageId: string,
    fileId: string,
  ): Promise<boolean> {
    const message = await this.databaseService.message.findUnique({
      where: { id: messageId },
      select: {
        authorId: true,
        directMessageGroupId: true,
        deletedAt: true,
        attachments: {
          where: { fileId },
          select: { id: true },
        },
      },
    });
    if (!message) {
      throw new NotFoundException('Message not found');
    }
    if (message.deletedAt || message.attachments.length === 0) {
      throw new ForbiddenException('Access denied');
    }
    if (message.authorId === userId) return true;
    if (!message.directMessageGroupId) {
      throw new ForbiddenException('Access denied');
    }
    const membership =
      await this.databaseService.directMessageGroupMember.findUnique({
        where: {
          groupId_userId: {
            groupId: message.directMessageGroupId,
            userId,
          },
        },
      });
    if (!membership) {
      this.logger.debug(
        `User ${userId} is not a member of DM group ${message.directMessageGroupId}, denying access to file ${fileId}`,
      );
      throw new ForbiddenException(
        'You must be a member of this conversation to access this file',
      );
    }
    return true;
  }
}
