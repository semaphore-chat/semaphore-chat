import { useState } from "react";
import { getApiUrl } from "../config/env";
import { getErrorMessage } from "../utils/format";
import { getAccessToken } from "../utils/tokenService";
import { fetchWithSession } from "../utils/authenticatedFetch";

/** A rejected upload: the status and the server's own message stay available for the caller to explain it. */
export class FileUploadError extends Error {
  constructor(
    readonly statusCode: number,
    /** What the server said, or null when it sent no usable message. */
    readonly serverMessage: string | null
  ) {
    super(serverMessage ?? `Upload failed with status ${statusCode}`);
    this.name = "FileUploadError";
  }
}

/** The server's reason for a failed upload, or `fallback` when it sent none. */
export function uploadErrorMessage(error: unknown, fallback: string): string {
  if (error instanceof FileUploadError) return error.serverMessage ?? fallback;
  return getErrorMessage(error, fallback);
}

export type ResourceType =
  | "USER_AVATAR"
  | "USER_BANNER"
  | "COMMUNITY_AVATAR"
  | "COMMUNITY_BANNER"
  | "MESSAGE_ATTACHMENT"
  | "CUSTOM_EMOJI"
  | "SOUNDBOARD_SOUND"
  | "ENCRYPTED_ATTACHMENT";

interface UploadFileOptions {
  resourceType: ResourceType;
  resourceId?: string | null;
}

interface UploadedFile {
  id: string;
  filename: string;
  mimeType: string;
  fileType: string;
  size: number;
  checksum: string;
  uploadedById: string;
  uploadedAt: string;
  resourceType: ResourceType;
  resourceId: string | null;
  storageType: string;
  deletedAt: string | null;
}

interface UseFileUploadReturn {
  uploadFile: (file: File, options: UploadFileOptions) => Promise<UploadedFile>;
  isUploading: boolean;
  error: Error | null;
  resetError: () => void;
}

export const useFileUpload = (): UseFileUploadReturn => {
  const [isUploading, setIsUploading] = useState(false);
  const [error, setError] = useState<Error | null>(null);

  const uploadFile = async (
    file: File,
    options: UploadFileOptions
  ): Promise<UploadedFile> => {
    setIsUploading(true);
    setError(null);

    try {
      const formData = new FormData();
      formData.append("file", file);
      formData.append("resourceType", options.resourceType);

      if (options.resourceId !== undefined) {
        formData.append("resourceId", options.resourceId || "");
      }

      if (!getAccessToken()) {
        throw new Error("No authentication token found");
      }

      // Small files only (pictures, emoji, sounds: attachments go through
      // uploadFileWithProgress), so sending one again after a 401 is cheap.
      const response = await fetchWithSession(getApiUrl("/file-upload"), {
        method: "POST",
        body: formData,
      });

      if (!response.ok) {
        const errorData = await response.json().catch(() => ({}));
        throw new FileUploadError(
          response.status,
          getErrorMessage(errorData, "") || null
        );
      }

      const uploadedFile: UploadedFile = await response.json();
      return uploadedFile;
    } catch (err) {
      const error = err instanceof Error ? err : new Error("Upload failed");
      setError(error);
      throw error;
    } finally {
      setIsUploading(false);
    }
  };

  const resetError = () => setError(null);

  return {
    uploadFile,
    isUploading,
    error,
    resetError,
  };
};
