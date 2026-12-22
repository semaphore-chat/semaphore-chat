# Orphaned files

An orphaned file is a stored upload, thumbnail or replay clip with no row in the database: nothing in the application can reach it, but it still takes up disk or bucket space and is still in your backups. Servers upgraded from an earlier version may have some, left behind when messages, channels, communities or users were deleted. Deleting these now removes their files.

Nothing removes old orphaned files automatically. A script lists them.

## List them

Run it where the backend runs, with the backend's environment and volumes:

```bash
# Docker Compose (production)
docker compose exec backend node dist/src/scripts/orphaned-files.js

# Kubernetes
kubectl exec deploy/<release>-backend -- node dist/src/scripts/orphaned-files.js
```

In a development checkout, run `pnpm run build` first.

It reads `FILE_UPLOAD_DEST`, `REPLAY_CLIPS_PATH` and, when `S3_BUCKET` is set, the S3 settings. Each line shows the storage type, size in bytes, last change and path or object key, followed by a total. The replay chunk directory (`REPLAY_SEGMENTS_PATH`) is not examined.

## Delete them

Take a backup first, and check the list. Then:

```bash
docker compose exec backend node dist/src/scripts/orphaned-files.js --delete
```

`--delete` removes only files that:

- have not changed for 7 days (change with `--min-age-days=N`, at least 1), and
- have a name the application gives a file (an upload, a thumbnail or a replay clip). Anything else in the directory or bucket is listed but left alone.

If the database has files in a storage type and none of them is found there, nothing is deleted from it: the script is probably looking in the wrong directory or bucket.

Do not run it against a directory or bucket that another Semaphore Chat instance also uses: the other instance's files have no row in this database.
