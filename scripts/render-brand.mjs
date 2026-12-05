/**
 * Rasterize the OpenSay brand mark into the Tauri icon assets.
 *
 * Usage:
 *   node scripts/render-brand.mjs            # write PNG/ICO into src-tauri/icons
 *   node scripts/render-brand.mjs --preview  # only write /tmp/brand/preview.png
 *
 * The mark itself lives in frontend/src/brand.ts (single source of truth).
 * Rendering goes through headless Chrome so the SVG gradient/clip are exact,
 * then sips/PIL produce the platform variants.
 *
 * The macOS Dock/Finder icon is layered and comes from scripts/build-appicon.mjs.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const ICONS = path.join(ROOT, 'src-tauri/icons');
const TMP = '/tmp/brand';
const CHROME = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';

/** Evaluate the string constants declared in brand.ts without a TS toolchain. */
function loadBrandSvg() {
  const src = fs.readFileSync(path.join(ROOT, 'frontend/src/brand.ts'), 'utf8');
  const consts = {};
  for (const m of src.matchAll(/^const (\w+) =\s*([\s\S]*?);$/gm)) {
    const [, name, raw] = m;
    const numeric = raw.trim();
    if (/^-?\d+(\.\d+)?$/.test(numeric)) {
      consts[name] = numeric;
      continue;
    }
    const parts = [...raw.matchAll(/'([^']*)'/g)].map((x) => x[1]);
    if (!parts.length) throw new Error(`cannot evaluate const ${name}`);
    consts[name] = parts.join('');
  }
  const tpl = src.match(/export const BRAND_SVG = `([\s\S]*?)`;/);
  if (!tpl) throw new Error('BRAND_SVG not found in brand.ts');
  const svg = tpl[1].replace(/\$\{(\w+)\}/g, (m, k) => {
    if (!(k in consts)) throw new Error(`unknown interpolation ${k}`);
    return consts[k];
  });
  if (/\$\{|\bundefined\b/.test(svg)) throw new Error('unresolved interpolation in BRAND_SVG');
  return svg;
}

/** Chrome rejects duplicate ids across inline SVGs, so namespace per instance. */
function instance(svg, size, id) {
  return svg
    .replace('width="1024" height="1024"', `width="${size}" height="${size}"`)
    .replace(/os-/g, `${id}-`);
}

function shot(html, out, w, h) {
  fs.writeFileSync(path.join(TMP, 'page.html'), html);
  // 显式指定用户数据目录：避免默认 profile 被其他 Chrome 实例锁定导致
  // headless 报 "Failed to create a unique user data directory"。
  const profile = path.join(TMP, 'chrome-profile');
  fs.mkdirSync(profile, { recursive: true });
  execFileSync(
    CHROME,
    [
      '--headless=new',
      '--disable-gpu',
      '--no-sandbox',
      '--hide-scrollbars',
      `--user-data-dir=${profile}`,
      `--window-size=${w},${h}`,
      `--screenshot=${out}`,
      `file://${path.join(TMP, 'page.html')}`,
    ],
    { stdio: ['ignore', 'ignore', 'pipe'] },
  );
  if (!fs.existsSync(out)) throw new Error(`chrome produced no screenshot: ${out}`);
}

function main() {
  fs.mkdirSync(TMP, { recursive: true });
  const svg = loadBrandSvg();
  fs.writeFileSync(path.join(TMP, 'mark.svg'), svg);

  const preview = `<!doctype html><meta charset="utf-8"><body style="margin:0;background:#1f1e1d;display:flex;gap:28px;align-items:center;padding:28px">${instance(svg, 320, 'a')}${instance(svg, 64, 'b')}${instance(svg, 32, 'c')}</body>`;
  shot(preview, path.join(TMP, 'preview.png'), 560, 400);
  if (process.argv.includes('--preview')) {
    console.log('preview:', path.join(TMP, 'preview.png'));
    return;
  }

  // 1) master 1024 render on a transparent page
  const master = `<!doctype html><meta charset="utf-8"><body style="margin:0;background:transparent">${instance(svg, 1024, 'm')}</body>`;
  const masterPng = path.join(TMP, 'master-1024.png');
  shot(master, masterPng, 1024, 1024);

  // 2) platform variants
  // Headless Chrome paints an opaque page, so cut the rounded tile out ourselves:
  // the tile is a 64-unit rounded rect with rx=14 -> 14/64 of the edge at any size.
  const py = `
import sys
from PIL import Image, ImageDraw

src_path, masked_path, opaque_path = sys.argv[1], sys.argv[2], sys.argv[3]
src = Image.open(src_path).convert('RGBA')
size = src.size[0]
scale = 4
big = Image.new('L', (size * scale, size * scale), 0)
radius = round(size * 14 / 64 * scale)
ImageDraw.Draw(big).rounded_rectangle((0, 0, size * scale - 1, size * scale - 1), radius, fill=255)
mask = big.resize((size, size), Image.LANCZOS)
masked = src.copy()
masked.putalpha(mask)
masked.save(masked_path)

flat = Image.new('RGB', src.size, (243, 237, 225))
flat.paste(masked, mask=masked.split()[3])
flat.save(opaque_path)
`;
  const maskedPng = path.join(TMP, 'master-masked.png');
  const opaquePng = path.join(TMP, 'master-opaque.png');
  execFileSync('python3', ['-c', py, masterPng, maskedPng, opaquePng]);
  fs.copyFileSync(maskedPng, masterPng);

  const resize = (from, to, size) =>
    execFileSync('sips', ['-z', String(size), String(size), from, '--out', to], { stdio: 'ignore' });

  fs.mkdirSync(ICONS, { recursive: true });
  const png = (name, size, from = masterPng) => {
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
  execFileSync('python3', ['-c', icoPy, masterPng, path.join(ICONS, 'icon.ico')]);

  // macOS .icns is NOT produced here: the Dock/Finder icon comes from the layered
  // Icon Composer document, see scripts/build-appicon.mjs.

  // iOS: opaque, no alpha (App Store rejects alpha)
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
  for (const [name, size] of ios) resize(opaquePng, path.join(iosDir, name), size);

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
    resize(masterPng, path.join(d, 'ic_launcher.png'), size);
    resize(masterPng, path.join(d, 'ic_launcher_round.png'), size);
    resize(masterPng, path.join(d, 'ic_launcher_foreground.png'), size);
  }

  console.log('icons written to', ICONS);
}

main();
