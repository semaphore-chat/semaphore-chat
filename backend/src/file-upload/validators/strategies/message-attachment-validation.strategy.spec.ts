import { MessageAttachmentValidationStrategy } from './message-attachment-validation.strategy';

describe('MessageAttachmentValidationStrategy', () => {
  let strategy: MessageAttachmentValidationStrategy;

  beforeEach(() => {
    strategy = new MessageAttachmentValidationStrategy();
  });

  it('should be defined', () => {
    expect(strategy).toBeDefined();
  });

  describe('getAllowedMimeTypes', () => {
    it('should return array of allowed MIME types', () => {
      const mimeTypes = strategy.getAllowedMimeTypes();

      expect(Array.isArray(mimeTypes)).toBe(true);
      expect(mimeTypes.length).toBeGreaterThan(0);
    });

    it('should include image MIME types', () => {
      const mimeTypes = strategy.getAllowedMimeTypes();

      expect(mimeTypes).toContain('image/jpeg');
      expect(mimeTypes).toContain('image/jpg');
      expect(mimeTypes).toContain('image/png');
      expect(mimeTypes).toContain('image/gif');
      expect(mimeTypes).toContain('image/webp');
      expect(mimeTypes).toContain('image/svg+xml');
    });

    it('should include video MIME types', () => {
      const mimeTypes = strategy.getAllowedMimeTypes();

      expect(mimeTypes).toContain('video/mp4');
      expect(mimeTypes).toContain('video/webm');
      expect(mimeTypes).toContain('video/ogg');
      expect(mimeTypes).toContain('video/quicktime');
      expect(mimeTypes).toContain('video/x-msvideo');
    });

    it('should include document MIME types', () => {
      const mimeTypes = strategy.getAllowedMimeTypes();

      expect(mimeTypes).toContain('application/pdf');
      expect(mimeTypes).toContain('application/msword');
      expect(mimeTypes).toContain(
        'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
      );
      expect(mimeTypes).toContain('application/vnd.ms-excel');
      expect(mimeTypes).toContain(
        'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
      );
      expect(mimeTypes).toContain('text/plain');
      expect(mimeTypes).toContain('text/csv');
    });

    it('should include archive MIME types', () => {
      const mimeTypes = strategy.getAllowedMimeTypes();

      expect(mimeTypes).toContain('application/zip');
      expect(mimeTypes).toContain('application/x-zip-compressed');
      expect(mimeTypes).toContain('application/vnd.rar');
      expect(mimeTypes).toContain('application/x-rar-compressed');
      expect(mimeTypes).toContain('application/x-7z-compressed');
      expect(mimeTypes).toContain('application/gzip');
      expect(mimeTypes).not.toContain('application/octet-stream');
    });

    it('should include audio MIME types', () => {
      const mimeTypes = strategy.getAllowedMimeTypes();

      expect(mimeTypes).toContain('audio/mpeg');
      expect(mimeTypes).toContain('audio/wav');
      expect(mimeTypes).toContain('audio/ogg');
      expect(mimeTypes).toContain('audio/webm');
      expect(mimeTypes).toContain('audio/aac');
    });

    it('should return all RAR variations', () => {
      const mimeTypes = strategy.getAllowedMimeTypes();

      expect(mimeTypes).toContain('application/vnd.rar');
      expect(mimeTypes).toContain('application/x-rar-compressed');
      expect(mimeTypes).toContain('application/x-rar');
      expect(mimeTypes).toContain('application/rar');
    });
  });

  describe('getMaxFileSize', () => {
    it('has no limit of its own below the highest an admin can set', () => {
      expect(strategy.getMaxFileSize()).toBe(2047 * 1024 * 1024);
    });
  });

  describe('getValidationDescription', () => {
    it('should return description string', () => {
      const description = strategy.getValidationDescription();

      expect(description).toBeDefined();
      expect(typeof description).toBe('string');
      expect(description.length).toBeGreaterThan(0);
    });

    it('should name the file types', () => {
      const description = strategy.getValidationDescription();

      expect(description).toContain('Images');
      expect(description).toContain('videos');
      expect(description).toContain('audio');
    });
  });
});
