export function rasterizeSvg(
  svg: string,
  ratio: number,
): Promise<{ width: number; height: number; data: Uint8Array }>;
