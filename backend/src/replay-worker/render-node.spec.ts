import { findRenderNode, type RenderNodeFs } from './render-node';

const fs = (vendors: Record<string, string>): RenderNodeFs => ({
  devices: () => ['card0', 'card1', ...Object.keys(vendors)],
  vendor: (node) => vendors[node] ?? '',
});

describe('findRenderNode', () => {
  it('finds the Intel node for QSV, whatever its number', () => {
    const nodes = fs({ renderD129: '0x10de', renderD130: '0x8086' });
    expect(findRenderNode('h264_qsv', nodes)).toBe('/dev/dri/renderD130');
  });

  it('prefers Intel, then AMD, for VAAPI, in node order', () => {
    expect(
      findRenderNode(
        'h264_vaapi',
        fs({
          renderD129: '0x1002',
          renderD128: '0x1002',
          renderD131: '0x8086',
        }),
      ),
    ).toBe('/dev/dri/renderD131');
    expect(
      findRenderNode(
        'h264_vaapi',
        fs({ renderD129: '0x1002', renderD128: '0x1002' }),
      ),
    ).toBe('/dev/dri/renderD128');
  });

  it('finds nothing without a matching node', () => {
    expect(findRenderNode('h264_qsv', fs({ renderD128: '0x10de' }))).toBeNull();
    expect(findRenderNode('h264_qsv', fs({}))).toBeNull();
    expect(findRenderNode('libx264', fs({ renderD128: '0x8086' }))).toBeNull();
  });
});
