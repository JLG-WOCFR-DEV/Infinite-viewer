const SMALL_TEXT_CONTRAST_RATIO = 4.5;

function srgbChannel(value: number): number {
  const channel = value / 255;
  return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
}

export function relativeLuminance(hex: string): number {
  if (!/^#[0-9a-fA-F]{6}$/.test(hex)) {
    throw new TypeError(`Expected a 7-character hex color, received ${hex}`);
  }
  const value = Number.parseInt(hex.slice(1), 16);
  const red = srgbChannel((value >> 16) & 255);
  const green = srgbChannel((value >> 8) & 255);
  const blue = srgbChannel(value & 255);
  return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
}

export function contrastRatio(foreground: string, background: string): number {
  const first = relativeLuminance(foreground);
  const second = relativeLuminance(background);
  const lighter = Math.max(first, second);
  const darker = Math.min(first, second);
  return (lighter + 0.05) / (darker + 0.05);
}

export function meetsSmallTextContrast(foreground: string, background: string): boolean {
  return contrastRatio(foreground, background) >= SMALL_TEXT_CONTRAST_RATIO;
}
