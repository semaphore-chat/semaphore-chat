/** Pictures made in the page for the picture field's stories: a canvas drawing, the same every time. */

export async function testPicture(width = 1200, height = 800): Promise<File> {
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const context = canvas.getContext('2d')!;
  const colours = ['#8E75FF', '#FF9A6B', '#6FD39A', '#6BC5E0'];
  colours.forEach((colour, index) => {
    context.fillStyle = colour;
    context.fillRect((index % 2) * (width / 2), Math.floor(index / 2) * (height / 2), width / 2, height / 2);
  });
  context.fillStyle = '#ffffff';
  context.beginPath();
  context.arc(width / 2, height / 2, height / 5, 0, Math.PI * 2);
  context.fill();
  const blob = await new Promise<Blob>((resolve) => canvas.toBlob((made) => resolve(made!), 'image/png'));
  return new File([blob], 'picture.png', { type: 'image/png' });
}

/** Picks a file in the last field whose input is "Choose a new `noun`". False until the field is there. */
export function pickFile(noun: string, file: File): boolean {
  const input = Array.from(document.querySelectorAll<HTMLInputElement>(`input[aria-label="Choose a new ${noun}"]`)).pop();
  if (!input) return false;
  const data = new DataTransfer();
  data.items.add(file);
  input.files = data.files;
  input.dispatchEvent(new Event('change', { bubbles: true }));
  return true;
}
