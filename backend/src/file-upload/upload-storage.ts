import { diskStorage, StorageEngine } from 'multer';
import { removeUpload } from './remove-upload.util';

/**
 * Multer's disk storage, which also removes the partial file when writing it
 * fails. Multer does not always do that itself, and no interceptor sees a
 * failure that happens while it is still receiving the file.
 */
export function uploadStorage(destination: string): StorageEngine {
  const disk = diskStorage({ destination });
  return {
    _handleFile(req, file, callback) {
      disk._handleFile(req, file, (error, info) => {
        // Set by disk storage once it starts writing
        const { path } = file;
        if (error && path) {
          void removeUpload(path).then(() => callback(error));
        } else {
          callback(error, info);
        }
      });
    },
    _removeFile(req, file, callback) {
      disk._removeFile(req, file, callback);
    },
  };
}
