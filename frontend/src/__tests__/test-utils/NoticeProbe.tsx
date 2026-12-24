import { useNotice } from '../../contexts/noticeChannel';

/** Stands in for the shell's toast in a test that renders no shell: the app's notice as plain text. */
export function NoticeProbe() {
  const notice = useNotice();
  return notice ? (
    <div role="alert" data-severity={notice.severity}>
      {notice.message}
    </div>
  ) : null;
}
