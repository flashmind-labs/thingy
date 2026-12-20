export interface SignIn { address: string | null; code: string | null }

export async function decodeImage(file: File): Promise<string> {
  const bitmap = await createImageBitmap(file);
  try {
    const value = await decode(bitmap, bitmap.width, bitmap.height);
    if (!value) throw new Error("No QR code found in that image.");
    return value;
  } finally { bitmap.close(); }
}

export async function decode(source: CanvasImageSource, width: number, height: number) {
  const { default: jsQR } = await import("jsqr");
  const canvas = document.createElement("canvas");
  const scale = Math.min(1, 1200 / Math.max(width, height));
  canvas.width = width * scale;
  canvas.height = height * scale;
  const context = canvas.getContext("2d");
  if (!context) throw new Error("Cannot read this image.");
  context.drawImage(source, 0, 0, canvas.width, canvas.height);
  return jsQR(context.getImageData(0, 0, canvas.width, canvas.height).data, canvas.width, canvas.height)?.data ?? null;
}
