import { deflateSync, inflateSync } from 'node:zlib';

function crc32(bytes: Buffer): number {
  let crc = 0xffffffff;
  for (const byte of bytes) {
    crc ^= byte;
    for (let bit = 0; bit < 8; bit += 1) crc = (crc >>> 1) ^ (crc & 1 ? 0xedb88320 : 0);
  }
  return (crc ^ 0xffffffff) >>> 0;
}
function chunk(tag: string, data: Buffer): Buffer {
  const typed = Buffer.concat([Buffer.from(tag), data]);
  const size = Buffer.alloc(4);
  size.writeUInt32BE(data.length);
  const checksum = Buffer.alloc(4);
  checksum.writeUInt32BE(crc32(typed));
  return Buffer.concat([size, typed, checksum]);
}
const control = (sequence: number, duration: number) => {
  const data = Buffer.alloc(26);
  data.writeUInt32BE(sequence);
  data.writeUInt32BE(3, 4);
  data.writeUInt32BE(2, 8);
  data.writeUInt16BE(duration, 20);
  data.writeUInt16BE(1000, 22);
  return data;
};
const frame = (rgba: readonly number[]) =>
  deflateSync(
    Buffer.from([
      0,
      ...Array.from({ length: 3 }, () => rgba).flat(),
      0,
      ...Array.from({ length: 3 }, () => rgba).flat(),
    ]),
  );

export function syntheticApng(): Buffer {
  const header = Buffer.alloc(13);
  header.writeUInt32BE(3);
  header.writeUInt32BE(2, 4);
  header[8] = 8;
  header[9] = 6;
  const animation = Buffer.alloc(8);
  animation.writeUInt32BE(2);
  const second = Buffer.alloc(4);
  second.writeUInt32BE(2);
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk('IHDR', header),
    chunk('acTL', animation),
    chunk('fcTL', control(0, 20)),
    chunk('IDAT', frame([255, 0, 0, 255])),
    chunk('fcTL', control(1, 60)),
    chunk('fdAT', Buffer.concat([second, frame([0, 0, 255, 128])])),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}
/** Read our tiny exported non-interlaced RGBA PNG without a browser pixel transport. */
export function readSyntheticPng(bytes: Buffer): { width: number; height: number; rgba: number[] } {
  const width = bytes.readUInt32BE(16);
  const height = bytes.readUInt32BE(20);
  if (bytes[24] !== 8 || bytes[25] !== 6 || bytes[28] !== 0)
    throw new Error('Unexpected exported PNG encoding');
  const chunks: Buffer[] = [];
  for (let offset = 8; offset + 12 <= bytes.length;) {
    const size = bytes.readUInt32BE(offset);
    const tag = bytes.toString('ascii', offset + 4, offset + 8);
    if (tag === 'IDAT') chunks.push(bytes.subarray(offset + 8, offset + 8 + size));
    offset += size + 12;
  }
  const raw = inflateSync(Buffer.concat(chunks));
  const stride = width * 4;
  const rgba = Buffer.alloc(width * height * 4);
  for (let y = 0; y < height; y += 1) {
    const filter = raw[y * (stride + 1)];
    for (let x = 0; x < stride; x += 1) {
      const left = x >= 4 ? (rgba[y * stride + x - 4] ?? 0) : 0;
      const above = y > 0 ? (rgba[(y - 1) * stride + x] ?? 0) : 0;
      const corner = y > 0 && x >= 4 ? (rgba[(y - 1) * stride + x - 4] ?? 0) : 0;
      let predictor = 0;
      if (filter === 1) predictor = left;
      else if (filter === 2) predictor = above;
      else if (filter === 3) predictor = Math.floor((left + above) / 2);
      else if (filter === 4) {
        const p = left + above - corner;
        const a = Math.abs(p - left),
          b = Math.abs(p - above),
          c = Math.abs(p - corner);
        predictor = a <= b && a <= c ? left : b <= c ? above : corner;
      } else if (filter !== 0) throw new Error('Invalid PNG filter');
      rgba[y * stride + x] = ((raw[y * (stride + 1) + 1 + x] ?? 0) + predictor) & 255;
    }
  }
  return { width, height, rgba: [...rgba] };
}
