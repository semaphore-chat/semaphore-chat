import {
  attachmentCapFor,
  MAX_AUDIO_ATTACHMENT_BYTES,
  MAX_DOCUMENT_ATTACHMENT_BYTES,
  MAX_IMAGE_ATTACHMENT_BYTES,
  MAX_VIDEO_ATTACHMENT_BYTES,
} from './storage-limits.constant';

describe('attachmentCapFor', () => {
  it('returns the 500MB cap for video types', () => {
    expect(attachmentCapFor('video/mp4')).toBe(MAX_VIDEO_ATTACHMENT_BYTES);
    expect(attachmentCapFor('video/quicktime')).toBe(500 * 1024 * 1024);
  });

  it('returns the 25MB cap for image types', () => {
    expect(attachmentCapFor('image/png')).toBe(MAX_IMAGE_ATTACHMENT_BYTES);
    expect(attachmentCapFor('image/jpeg')).toBe(25 * 1024 * 1024);
  });

  it('returns the 50MB cap for audio types', () => {
    expect(attachmentCapFor('audio/mpeg')).toBe(MAX_AUDIO_ATTACHMENT_BYTES);
    expect(attachmentCapFor('audio/wav')).toBe(50 * 1024 * 1024);
  });

  it('returns the 100MB cap for unknown types', () => {
    expect(attachmentCapFor('application/pdf')).toBe(
      MAX_DOCUMENT_ATTACHMENT_BYTES,
    );
    expect(attachmentCapFor('unknown/type')).toBe(100 * 1024 * 1024);
  });

  it('returns the document cap for an empty type', () => {
    expect(attachmentCapFor('')).toBe(MAX_DOCUMENT_ATTACHMENT_BYTES);
  });

  it('matches MIME prefixes case-sensitively, treating upper-case types as documents', () => {
    expect(attachmentCapFor('IMAGE/PNG')).toBe(MAX_DOCUMENT_ATTACHMENT_BYTES);
  });
});
