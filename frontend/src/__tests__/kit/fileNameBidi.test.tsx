import { describe, expect, it, vi } from 'vitest';
import { screen } from '@testing-library/react';
import { AttachmentTile } from '../../kit';
import { downloadBlob } from '../../utils/format';
import { renderWithKit } from '../test-utils/renderWithKit';
import { MediaViewer } from '../../kit';

const dirty = 'report‮gnp.exe⁦';
const clean = 'reportgnp.exe';

describe('file names drop bidi controls', () => {
  it('AttachmentTile shows and labels a file with the cleaned name', () => {
    const { container } = renderWithKit(<AttachmentTile kind="file" name={dirty} detail="1 KB" onOpen={() => {}} />);
    expect(container.textContent).toContain(clean);
    expect(container.textContent).not.toMatch(/[‪-‮⁦-⁩]/);
    expect(screen.getByRole('button').getAttribute('aria-label') ?? '').not.toMatch(/‮/);
  });

  it('AttachmentTile in an upload row labels with the cleaned name', () => {
    renderWithKit(<AttachmentTile kind="file" name={dirty} progress={0.5} onRemove={() => {}} />);
    expect(screen.getByLabelText(`Remove ${clean}`)).toBeInTheDocument();
  });

  it('downloadBlob saves under the cleaned name', () => {
    let saved = '';
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) {
      saved = this.download;
    });
    downloadBlob('blob:x', dirty);
    expect(saved).toBe(clean);
    click.mockRestore();
  });

  it('the kit viewer heading and labels use the cleaned name', () => {
    renderWithKit(
      <MediaViewer open items={[{ src: 'blob:x', name: dirty }]} index={0} onIndexChange={() => {}} onClose={() => {}} onDownload={() => {}} />,
    );
    expect(document.body.innerHTML).not.toMatch(/\u202E/);
    expect(screen.getByLabelText(`Download ${clean}`)).toBeInTheDocument();
  });
});
