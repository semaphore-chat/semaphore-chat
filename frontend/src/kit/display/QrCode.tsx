import { useEffect, useState, type JSX } from 'react';
import { styled } from '@mui/material/styles';
import { colourParams } from '../../theme/generated/colourParams';
import { tokens } from '../../theme/generated/tokens';
import { Button } from '../controls/Button';
import { Text } from '../typography/Text';
import { kitTheme } from '../theme/KitProvider';
import { standOutFill, useSurface, type Surface } from '../theme/onSurface';
import { transientProps } from '../theme/transientProps';
import { Spinner } from './Spinner';

/** `layout.codeSm` or `layout.codeMd`: 160 or 200 px square. */
export type QrCodeSize = 'sm' | 'md';

export interface QrCodeProps {
  /**
   * What the code holds; `null` while it is not known yet. It may be a secret: it is only drawn, and goes into no
   * attribute, title, message or log.
   */
  text: string | null;
  /** The accessible name of the drawn code, and of the wait for it. Say what to do, not what the code holds. */
  label: string;
  size?: QrCodeSize;
}

/** The margin a scanner needs round the code, in modules. */
const QUIET_ZONE = 4;

const SIZES: Record<QrCodeSize, number> = { sm: tokens.layout.codeSm, md: tokens.layout.codeMd };

/** A drawn code: its side in modules (quiet zone included) and the dark modules as one path. */
interface Drawing {
  side: number;
  path: string;
}

/** One subpath per run of dark modules in a row, in module units. */
function toPath(rows: boolean[][]): string {
  let path = '';
  rows.forEach((row, y) => {
    for (let x = 0; x < row.length; x += 1) {
      if (!row[x]) continue;
      let end = x + 1;
      while (end < row.length && row[end]) end += 1;
      path += `M${x} ${y}h${end - x}v1h${x - end}z`;
      x = end;
    }
  });
  return path;
}

/** `unloaded`: the drawing library could not be fetched. `impossible`: no code can hold the text (empty or too long). */
type Failure = 'unloaded' | 'impossible';

/** The library is loaded on first use. */
async function draw(text: string): Promise<Drawing | Failure> {
  if (text === '') return 'impossible';
  let library: typeof import('qr');
  try {
    library = await import('qr');
  } catch {
    return 'unloaded';
  }
  try {
    const rows = library.encodeQR(text, 'raw', { ecc: 'medium', border: QUIET_ZONE });
    return { side: rows.length, path: toPath(rows) };
  } catch {
    // The library's messages can quote the text, which may be a secret: nothing is reported.
    return 'impossible';
  }
}

const Box = styled('div', { shouldForwardProp: transientProps })<{ $side: number; $on: Surface }>(
  ({ theme, $side, $on }) => ({
    boxSizing: 'border-box',
    display: 'flex',
    flexDirection: 'column',
    gap: `${tokens.space.sm}px`,
    alignItems: 'center',
    justifyContent: 'center',
    flexShrink: 0,
    width: `${$side}px`,
    height: `${$side}px`,
    padding: `${tokens.space.md}px`,
    textAlign: 'center',
    borderRadius: `${tokens.radius.md}px`,
    background: standOutFill(kitTheme(theme).palette, $on),
  }),
);

const Code = styled('svg')({
  display: 'block',
  flexShrink: 0,
  borderRadius: `${tokens.radius.md}px`,
});

/**
 * A text as a QR code (error correction M), black on white in every theme, with the four-module margin a scanner
 * needs. While the text is `null` it holds the same space with a spinner.
 */
export function QrCode({ text, label, size = 'md' }: QrCodeProps): JSX.Element {
  const on = useSurface();
  const side = SIZES[size];
  const [result, setResult] = useState<{ text: string; drawing: Drawing | Failure } | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    if (text === null) return undefined;
    let current = true;
    void draw(text).then((drawing) => {
      if (current) setResult({ text, drawing });
    });
    return () => {
      current = false;
    };
  }, [text, attempt]);

  // A drawing of an earlier text is never shown for this one.
  if (text === null || result?.text !== text) {
    return (
      <Box $side={side} $on={on}>
        <Spinner size="lg" label={label} />
      </Box>
    );
  }
  const { drawing } = result;
  if (drawing === 'unloaded') {
    return (
      <Box $side={side} $on={on} role="status">
        <Text variant="meta">Couldn&rsquo;t load the code.</Text>
        <Button
          size="sm"
          variant="ghost"
          onClick={() => {
            setResult(null);
            setAttempt((n) => n + 1);
          }}
        >
          Try again
        </Button>
      </Box>
    );
  }
  if (drawing === 'impossible') {
    return (
      <Box $side={side} $on={on} role="status">
        <Text variant="meta">Can&rsquo;t show the code.</Text>
      </Box>
    );
  }
  return (
    <Code
      role="img"
      aria-label={label}
      width={side}
      height={side}
      viewBox={`0 0 ${drawing.side} ${drawing.side}`}
      // Module edges stay hard at any pixel ratio.
      shapeRendering="crispEdges"
    >
      <rect width={drawing.side} height={drawing.side} fill={colourParams.code.paper} />
      <path d={drawing.path} fill={colourParams.code.ink} />
    </Code>
  );
}
