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

It reads `FILE_UPLOAD_DEST`, `REPLAY_CLIPS_PATH` and, when `S3_BUCKET` is set, the S3 settings. When `REPLAY_CLIPS_PATH` is not set, local clips are looked for in `replays` inside `FILE_UPLOAD_DEST` and in the old default `/app/uploads/replays`. Each line shows the storage type, size in bytes, last change and path or object key, followed by a total. The replay chunk directory (`REPLAY_SEGMENTS_PATH`) is not examined.

## Unused avatars and banners

Replacing or clearing a profile picture or banner deletes the previous file. Earlier versions kept it. The script lists those too, on lines starting with `picture`: avatars and banners that no profile, message, clip, emoji, sound or community uses.

With `--delete` it marks the ones uploaded more than 7 days ago (`--min-age-days`) as deleted, and the running backend removes their files within 10 minutes. The limits on mostly orphaned storage below do not apply to these, because they come from the database.

## Delete them

Take a backup first, and check the list. Then:

```bash
docker compose exec backend node dist/src/scripts/orphaned-files.js --delete
```

`--delete` removes only files that:

- have not changed for 7 days (change with `--min-age-days=N`, at least 1), and
- are named and placed the way the application stores them: in S3, the whole key is an upload's 32-character name or `thumbnails/<id>.jpg`; on local storage, the same relative to the upload directory, or a replay clip in the clips directory. Anything else is listed but left alone.

It deletes nothing from a storage type, and exits with an error, when:

- none of the files listed there has a database row (for example an empty or wrong database, or the wrong bucket), or
- more than half of them have no row. If you have checked the list and that is expected, add `--allow-mostly-orphans`.

**Shared directories and buckets.** Do not run `--delete` against a directory or bucket that anything else writes to: another Semaphore Chat instance, a restored or staging copy of this one, or another application. Their files have no row in this database, and another instance's files have the same names as this one's, so the name check cannot tell them apart.
