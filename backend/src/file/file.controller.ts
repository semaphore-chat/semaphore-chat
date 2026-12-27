import { stripBidiControls } from '@/common/utils/bidi.utils';
import {
  Controller,
  Get,
  NotFoundException,
  Param,
  Req,
  Res,
  StreamableFile,
  UseGuards,
  ParseUUIDPipe,
} from '@nestjs/common';
import { ApiOkResponse } from '@nestjs/swagger';
import { Request, Response } from 'express';
import { ResourceType } from '@prisma/client';
import { Readable } from 'stream';
import { FileService } from './file.service';
import { SignedUrlService } from './signed-url.service';
import { StorageService } from '@/storage/storage.service';

import { FileAccessGuard } from '@/file/file-access/file-access.guard';
import { FileAuthGuard } from '@/file/file-auth.guard';
import { JwtAuthGuard } from '@/auth/jwt-auth.guard';
import { OptionalJwtAuthGuard } from '@/auth/optional-jwt-auth.guard';
import { Public } from '@/auth/public.decorator';
import { FileMetadataResponseDto } from './dto/file-metadata-response.dto';
import { SignedUrlResponseDto } from './dto/signed-url-response.dto';
import { AuthenticatedRequest } from '@/types';
import {
  STORED_FILE_CSP,
  contentDispositionHeader,
  dispositionFor,
  normaliseMimeType,
} from './file-disposition';
import { fileEtag, ifNoneMatches, thumbnailEtag } from './file-etag';
import { CheckedElsewhere } from '@/auth/checked-elsewhere.decorator';

/**
 * 304. An empty stream rather than an empty buffer: that would be given a `Content-Length: 0`, which a cache may take
 * as the file's. The caller sets `Content-Type` first, or the cached one is replaced by octet-stream.
 */
function notModified(res: Response): StreamableFile {
  res.status(304);
  return new StreamableFile(Readable.from([]));
}

@Controller('file')
export class FileController {
  constructor(
    private readonly fileService: FileService,
    private readonly signedUrlService: SignedUrlService,
    private readonly storageService: StorageService,
  ) {}

  @Get(':id/signed-url')
  @UseGuards(JwtAuthGuard, FileAccessGuard)
  @ApiOkResponse({ type: SignedUrlResponseDto })
  @CheckedElsewhere('FileAccessGuard decides, by file type')
  async getSignedUrl(
    @Param('id', ParseUUIDPipe) id: string,
    @Req() req: AuthenticatedRequest,
  ): Promise<{ url: string; expiresAt: string }> {
    const file = await this.fileService.findOne(id);
    if (!file) {
      throw new NotFoundException('File not found');
    }

    const { url, expiresAt } = this.signedUrlService.generateSignedUrl(
      `/api/file/${id}`,
      id,
      req.user.id,
    );

    return { url, expiresAt: expiresAt.toISOString() };
  }

  @Public()
  @Get(':id/metadata')
  @UseGuards(OptionalJwtAuthGuard, FileAuthGuard, FileAccessGuard)
  @ApiOkResponse({ type: FileMetadataResponseDto })
  async getFileMetadata(
    @Param('id', ParseUUIDPipe) id: string,
  ): Promise<FileMetadataResponseDto> {
    const file = await this.fileService.findOne(id);
    if (!file) {
      throw new NotFoundException('File not found');
    }

    return {
      id: file.id,
      filename: stripBidiControls(file.filename),
      mimeType: file.mimeType,
      fileType: file.fileType,
      size: file.size,
      hasThumbnail: !!file.thumbnailPath,
      width: file.width ?? null,
      height: file.height ?? null,
    };
  }

  @Public()
  @Get(':id/thumbnail')
  @UseGuards(OptionalJwtAuthGuard, FileAuthGuard, FileAccessGuard)
  @ApiOkResponse({
    description: 'JPEG thumbnail bytes',
    content: {
      'image/jpeg': { schema: { type: 'string', format: 'binary' } },
    },
  })
  async getFileThumbnail(
    @Param('id', ParseUUIDPipe) id: string,
    @Req() req: Request,
    @Res({ passthrough: true }) res: Response,
  ): Promise<StreamableFile> {
    const file = await this.fileService.findOne(id);
    if (!file) {
      throw new NotFoundException('File not found');
    }

    if (!file.thumbnailPath) {
      throw new NotFoundException('No thumbnail available for this file');
    }

    const etag = thumbnailEtag(file);
    const unchanged = ifNoneMatches(req.headers['if-none-match'], etag);

    res.set({
      ETag: etag,
      'Content-Type': 'image/jpeg',
      'X-Content-Type-Options': 'nosniff',
      'Content-Security-Policy': STORED_FILE_CSP,
      'Cache-Control': 'private, max-age=86400', // Thumbnails are immutable, cache 24h in user's browser
      'Cross-Origin-Resource-Policy': 'cross-origin', // Allow Electron (different origin) to load
    });

    if (unchanged) return notModified(res);

    // Per-record provider resolution: a mixed instance can have both
    // LOCAL and S3 files, each served by its own storageType's provider.
    const provider = this.storageService.getProvider(file.storageType);
    const stream = await provider.getReadStream(file.thumbnailPath);

    return new StreamableFile(stream);
  }

  @Public()
  @Get(':id')
  @UseGuards(OptionalJwtAuthGuard, FileAuthGuard, FileAccessGuard)
  @ApiOkResponse({
    description:
      'Raw file bytes; Content-Type is the stored file MIME type and supports Range requests',
    content: {
      'application/octet-stream': {
        schema: { type: 'string', format: 'binary' },
      },
    },
  })
  async getFile(
    @Param('id', ParseUUIDPipe) id: string,
    @Req() req: Request,
    @Res({ passthrough: true }) res: Response,
  ): Promise<StreamableFile> {
    const file = await this.fileService.findOne(id);
    if (!file) {
      throw new NotFoundException('File not found');
    }

    // Per-record provider resolution: a mixed instance can have both
    // LOCAL and S3 files, each served by its own storageType's provider.
    // Access control (FileAuthGuard / FileAccessGuard) has already run by
    // this point — the backend always streams object bytes through this
    // route rather than redirecting to a presigned URL, so that guard
    // chain stays the single source of truth for file access.
    const provider = this.storageService.getProvider(file.storageType);

    // Stored types are client-declared: normalise, and force download for
    // anything that can run script. `?download=1` (the web client's download
    // link) forces it for any type: it can only make a response stricter.
    const contentType = normaliseMimeType(file.mimeType);
    const disposition =
      file.resourceType === ResourceType.ENCRYPTED_ATTACHMENT ||
      req.query?.download === '1'
        ? 'attachment'
        : dispositionFor(contentType);

    const fileSize = file.size;
    const etag = fileEtag(file);
    // A range is of the file `If-Range` names; another one gets all of this one
    const ifRange = req.headers['if-range'];
    const rangeHeader =
      ifRange === undefined || ifRange === etag ? req.headers.range : undefined;

    res.set({
      'Accept-Ranges': 'bytes',
      ETag: etag,
      'X-Content-Type-Options': 'nosniff',
      'Content-Security-Policy': STORED_FILE_CSP,
      'Content-Disposition': contentDispositionHeader(
        disposition,
        stripBidiControls(file.filename),
      ),
      'Cross-Origin-Resource-Policy': 'cross-origin', // Allow Electron (different origin) to load
    });

    // Comes before Range (RFC 9110 13.2.2)
    if (ifNoneMatches(req.headers['if-none-match'], etag)) {
      res.set({ 'Content-Type': contentType });
      return notModified(res);
    }

    // Handle Range requests for streaming
    if (rangeHeader) {
      const match = rangeHeader.match(/bytes=(\d+)-(\d*)/);
      if (match) {
        const start = parseInt(match[1], 10);
        const end = match[2] ? parseInt(match[2], 10) : fileSize - 1;

        // Validate range: reject only when start is beyond EOF or inverted
        if (start >= fileSize || start > end) {
          res.status(416).set({
            'Content-Range': `bytes */${fileSize}`,
          });
          return new StreamableFile(Buffer.alloc(0));
        }

        // Clamp end to file boundary (per RFC 7233 §2.1)
        const clampedEnd = Math.min(end, fileSize - 1);
        const chunkSize = clampedEnd - start + 1;
        const stream = await provider.getReadStream(file.storagePath, {
          start,
          end: clampedEnd,
        });

        res.status(206).set({
          'Content-Type': contentType,
          'Content-Range': `bytes ${start}-${clampedEnd}/${fileSize}`,
          'Content-Length': chunkSize,
        });

        return new StreamableFile(stream);
      }
    }

    // No Range header — serve full file
    const stream = await provider.getReadStream(file.storagePath);

    res.set({
      'Content-Type': contentType,
      'Content-Length': fileSize,
    });

    return new StreamableFile(stream);
  }
}
