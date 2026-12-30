import { crc32, deflateSync } from 'node:zlib'

type Rect = [x: number, y: number, w: number, h: number, rgb: [number, number, number]]

const SIGNATURE = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])

const chunk = (type: string, data: Buffer): Buffer => {
  const head = Buffer.alloc(8)
  head.writeUInt32BE(data.length)
  head.write(type, 4, 'ascii')
  const crc = Buffer.alloc(4)
  crc.writeUInt32BE(crc32(Buffer.concat([head.subarray(4), data])))
  return Buffer.concat([head, data, crc])
}


export const drawnPng = (width: number, height: number, rects: Rect[]): Buffer => {
  const pixels = Buffer.alloc((width * 3 + 1) * height, 255)
  for (let y = 0; y < height; y++) pixels[y * (width * 3 + 1)] = 0
  for (const [x, y, w, h, rgb] of rects) {
    for (let row = y; row < Math.min(y + h, height); row++) {
      for (let col = x; col < Math.min(x + w, width); col++) pixels.set(rgb, row * (width * 3 + 1) + 1 + col * 3)
    }
  }
  const header = Buffer.alloc(13)
  header.writeUInt32BE(width)
  header.writeUInt32BE(height, 4)
  header.set([8, 2, 0, 0, 0], 8)
  return Buffer.concat([
    SIGNATURE,
    chunk('IHDR', header),
    chunk('IDAT', deflateSync(pixels)),
    chunk('IEND', Buffer.alloc(0)),
  ])
}

