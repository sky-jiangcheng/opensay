/**
 * Rasterize the OpenSay mascot into the Tauri icon assets.
 *
 * Usage:
 *   node scripts/render-brand.mjs            # write PNG/ICO into src-tauri/icons
 *   node scripts/render-brand.mjs --preview  # only write /tmp/brand/preview.png
 *
 * Source of truth: brand/opensay-appicon-source.png — a full-bleed 3D clay render of
 * the mascot (cream background edge to edge, no rounded tile of its own). The artwork
 * has to be full-bleed because macOS, iOS and Windows all draw their own icon mask on
 * top of it; a tile baked into the PNG would show up as a square inside the mask.
 *
 * The in-app UI uses the mascot family instead (frontend/src/mascots.ts + brand/FAMILY.md):
 * large spots get the full illustration, 32-34px avatars get the simplified head.
 * The old vector mouth (frontend/src/brand.ts) was retired in v2 — its palette fought
 * the new identity and it collapsed into noise below 20px.
 *
 * The macOS Dock/Finder icon is a layered Icon Composer icon and comes from
 * scripts/build-appicon.mjs.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const ICONS = path.join(ROOT, 'src-tauri/icons');
const SOURCE = path.join(ROOT, 'brand/opensay-appicon-source.png');
const TMP = '/tmp/brand';

/** Corner radius of the rounded-square mask, as a fraction of the edge. */
const CORNER = 14 / 64;

/** Run an inline python snippet; the repo already depends on PIL for icon work. */
function py(code, ...args) {
  return execFileSync('python3', ['-c', code, ...args], { stdio: ['ignore', 'ignore', 'pipe'] });
}

function main() {
  fs.mkdirSync(TMP, { recursive: true });
  if (!fs.existsSync(SOURCE)) {
    throw new Error(`missing icon source: ${SOURCE} (see brand/prompts/prompt_D_appsource.txt)`);
  }

  // 1) master render, 1024 on the long side
  const masterPng = path.join(TMP, 'master-1024.png');
  execFileSync('sips', ['-z', '1024', '1024', SOURCE, '--out', masterPng], { stdio: 'ignore' });

  // 2) platform variants
  // Windows / Linux / Android draw the artwork as-is, so it needs the rounded shape
  // baked in with transparent corners. iOS must be fully opaque: App Store rejects alpha.
  const variants = `
import sys
from PIL import Image, ImageDraw

master, masked, opaque, opaque_rgba = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
src = Image.open(master).convert('RGBA')
size = src.size[0]
scale = 4
big = Image.new('L', (size * scale, size * scale), 0)
radius = round(size * ${CORNER} * scale)
ImageDraw.Draw(big).rounded_rectangle((0, 0, size * scale - 1, size * scale - 1), radius, fill=255)
mask = big.resize((size, size), Image.LANCZOS)
masked_im = src.copy()
masked_im.putalpha(mask)
masked_im.save(masked)

opaque_im = Image.new('RGB', src.size, (255, 240, 212))
opaque_im.paste(src.convert('RGB'), (0, 0))
opaque_im.save(opaque)

# 同样是满幅不透明画面，但带 alpha 通道（alpha 全 255）。
# iOS 除 1024 上架图外都必须走这一版：Tauri 的 generate_context! 宏校验图标
# 色彩类型，非 RGBA 会让 iOS 编译直接 panic（"icon ... is not RGBA"）。
opaque_rgba_im = Image.new('RGBA', src.size, (255, 240, 212, 255))
opaque_rgba_im.paste(src.convert('RGB'), (0, 0))
opaque_rgba_im.save(opaque_rgba)
`;
  const maskedPng = path.join(TMP, 'master-masked.png');
  const opaquePng = path.join(TMP, 'master-opaque.png');
  const opaqueRgbaPng = path.join(TMP, 'master-opaque-rgba.png');
  py(variants, masterPng, maskedPng, opaquePng, opaqueRgbaPng);

  const resize = (from, to, size) =>
    execFileSync('sips', ['-z', String(size), String(size), from, '--out', to], { stdio: 'ignore' });

  fs.mkdirSync(ICONS, { recursive: true });
  const png = (name, size, from = maskedPng) => {
    const dest = path.join(ICONS, name);
    resize(from, dest, size);
    return dest;
  };

  png('32x32.png', 32);
  png('64x64.png', 64);
  png('128x128.png', 128);
  png('128x128@2x.png', 256);
  png('256x256.png', 256);
  png('icon.png', 512);
  png('StoreLogo.png', 50);
  for (const [name, size] of [
    ['Square30x30Logo.png', 30],
    ['Square44x44Logo.png', 44],
    ['Square71x71Logo.png', 71],
    ['Square89x89Logo.png', 89],
    ['Square107x107Logo.png', 107],
    ['Square142x142Logo.png', 142],
    ['Square150x150Logo.png', 150],
    ['Square284x284Logo.png', 284],
    ['Square310x310Logo.png', 310],
  ]) {
    png(name, size);
  }

  // Windows store logos / .ico
  const icoPy = `
import sys
from PIL import Image
src = Image.open(sys.argv[1]).convert('RGBA')
src.save(sys.argv[2], sizes=[(16, 16), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
`;
  py(icoPy, maskedPng, path.join(ICONS, 'icon.ico'));

  // macOS .icns is NOT produced here: the Dock/Finder icon comes from the layered
  // Icon Composer document, see scripts/build-appicon.mjs.

  // iOS: 满幅不透明画面。两条硬约束同时成立：
  //   1) AppIcon-512@2x.png（1024 上架图）必须无 alpha —— App Store Connect 拒收带 alpha 的营销图；
  //   2) 其余图标必须是 RGBA —— Tauri 的 generate_context! 宏校验色彩类型，
  //      RGB 会让 iOS 编译 panic（"icon ... is not RGBA"），整条归档链路直接失败。
  const iosDir = path.join(ICONS, 'ios');
  const ios = [
    ['AppIcon-20x20@1x.png', 20],
    ['AppIcon-20x20@2x.png', 40],
    ['AppIcon-20x20@2x-1.png', 40],
    ['AppIcon-20x20@3x.png', 60],
    ['AppIcon-29x29@1x.png', 29],
    ['AppIcon-29x29@2x.png', 58],
    ['AppIcon-29x29@2x-1.png', 58],
    ['AppIcon-29x29@3x.png', 87],
    ['AppIcon-40x40@1x.png', 40],
    ['AppIcon-40x40@2x.png', 80],
    ['AppIcon-40x40@2x-1.png', 80],
    ['AppIcon-40x40@3x.png', 120],
    ['AppIcon-60x60@2x.png', 120],
    ['AppIcon-60x60@3x.png', 180],
    ['AppIcon-76x76@1x.png', 76],
    ['AppIcon-76x76@2x.png', 152],
    ['AppIcon-83.5x83.5@2x.png', 167],
    ['AppIcon-512@2x.png', 1024],
  ];
  fs.mkdirSync(iosDir, { recursive: true });
  for (const [name, size] of ios) {
    const from = name === 'AppIcon-512@2x.png' ? opaquePng : opaqueRgbaPng;
    resize(from, path.join(iosDir, name), size);
  }

  // Android mipmaps
  const android = path.join(ICONS, 'android');
  for (const [dir, size] of [
    ['mipmap-mdpi', 48],
    ['mipmap-hdpi', 72],
    ['mipmap-xhdpi', 96],
    ['mipmap-xxhdpi', 144],
    ['mipmap-xxxhdpi', 192],
  ]) {
    const d = path.join(android, dir);
    fs.mkdirSync(d, { recursive: true });
    resize(maskedPng, path.join(d, 'ic_launcher.png'), size);
    resize(maskedPng, path.join(d, 'ic_launcher_round.png'), size);
    resize(maskedPng, path.join(d, 'ic_launcher_foreground.png'), size);
  }

  if (process.argv.includes('--preview')) {
    // preview sheet: how the icon reads at dock / window / tray sizes
    const previewPy = `
import sys
from PIL import Image
src = Image.open(sys.argv[1]).convert('RGBA')
sizes = [320, 128, 64, 32]
sheet = Image.new('RGB', (sum(sizes) + 40 * (len(sizes) + 1), 400), (31, 30, 29))
x = 40
for s in sizes:
    im = src.resize((s, s), Image.LANCZOS)
    sheet.paste(im, (x, (400 - s) // 2), im)
    x += s + 40
sheet.save(sys.argv[2])
`;
    py(previewPy, maskedPng, path.join(TMP, 'preview.png'));
    console.log('preview:', path.join(TMP, 'preview.png'));
    return;
  }

  console.log('icons written to', ICONS);
}

main();
