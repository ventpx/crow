// Headless runners cannot rasterize SVGs with Crow's GPU renderer. The committed
// Windows icon already contains the 256 px PNG used by the Linux packages.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const out = process.argv[2];
const ico = readFileSync("crates/crow-app/assets/crow.ico");
let png;
for (let i = 0; i < ico.readUInt16LE(4); i++) {
  const entry = 6 + i * 16;
  if (ico[entry] !== 0 || ico[entry + 1] !== 0) continue; // 0 encodes 256 in ICO.
  const offset = ico.readUInt32LE(entry + 12);
  png = ico.subarray(offset, offset + ico.readUInt32LE(entry + 8));
  break;
}
if (!png || png.readUInt32BE(0) !== 0x89504e47 || png.readUInt32BE(16) !== 256 || png.readUInt32BE(20) !== 256) {
  throw new Error("crow.ico must contain a 256 x 256 PNG");
}
mkdirSync(out, { recursive: true });
writeFileSync(join(out, "crow.png"), png);
writeFileSync(join(out, "crow.ico"), ico);
