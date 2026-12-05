/**
 * Build the macOS/iOS layered app icon (Icon Composer `.icon`) from the brand mark.
 *
 * Usage:
 *   node scripts/build-appicon.mjs            # render layers + compile Assets.car / AppIcon.icns
 *   node scripts/build-appicon.mjs --review   # also export the four looks into /tmp/appicon-review
 *
 * Source of truth for the shapes is frontend/src/brand.ts (same paths as the in-app logo),
 * so the Dock icon and the UI mark can never drift apart.
 *
 * macOS renders the rounded mask, the Liquid Glass highlights, the shadow and the
 * dark / tinted / clear looks itself, so the layers here are flat shapes only:
 * no rounded tile, no margin, no shadow, no highlight stroke.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const ICON_DIR = path.join(ROOT, 'src-tauri/icons/AppIcon.icon');
const ASSETS = path.join(ICON_DIR, 'Assets');
const OUT = path.join(ROOT, 'src-tauri/icons');
const TMP = '/tmp/appicon';
const REVIEW = '/tmp/appicon-review';
const CHROME = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
/**
 * Icon Composer 的 `ictool` 只用于 `--review` 导出预览。Xcode 把它放在不同
 * 位置（独立安装 / Xcode 内嵌），按候选路径探测，避免相对拼接出错。
 */
const ICTOOL = [
  '/Applications/Icon Composer.app/Contents/Executables/ictool',
  '/Applications/Xcode.app/Contents/Applications/Icon Composer.app/Contents/Executables/ictool',
  '/Applications/Xcode.app/Contents/Developer/usr/bin/ictool',
].find((p) => fs.existsSync(p)) ?? '';

/** Evaluate the string constants declared in brand.ts without a TS toolchain. */
function loadBrand() {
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
  for (const key of ['LIPS', 'MOUTH', 'LIFT']) {
    if (!consts[key]) throw new Error(`missing ${key} in brand.ts`);
  }
  return consts;
}

function shot(svg, out) {
  const html = path.join(TMP, `${path.basename(out, '.png')}.html`);
  fs.writeFileSync(html, `<!doctype html><meta charset="utf-8"><body style="margin:0;background:transparent">${svg}</body>`);
  // 显式指定用户数据目录：避免默认 profile 被其他 Chrome 实例锁定，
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
      '--default-background-color=00000000',
      '--window-size=1024,1024',
      `--screenshot=${out}`,
      `file://${html}`,
    ],
    { stdio: ['ignore', 'ignore', 'pipe'] },
  );
  if (!fs.existsSync(out)) throw new Error(`chrome produced no screenshot: ${out}`);
}

const wrap = (body, defs = '') =>
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="1024" height="1024">${defs}${body}</svg>`;

function main() {
  fs.mkdirSync(TMP, { recursive: true });
  fs.mkdirSync(ASSETS, { recursive: true });
  const c = loadBrand();

  const mouthClip = `<clipPath id="m"><path d="${c.MOUTH}"/></clipPath>`;
  const lipGradient = `<linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${c.LIP_TOP}"/><stop offset="1" stop-color="${c.LIP_BOTTOM}"/></linearGradient>`;
  // Same optical lift as the in-app mark, so the Dock icon is centred too.
  const lift = (body) => `<g transform="translate(0 ${c.LIFT})">${body}</g>`;

  const layers = {
    // Lips: the clay silhouette with the speech-bubble tail.
    'lips.png': wrap(lift(`<path d="${c.LIPS}" fill="url(#g)"/>`), `<defs>${lipGradient}</defs>`),
    // Cavity: the dark inside of the open mouth.
    'cavity.png': wrap(lift(`<path d="${c.MOUTH}" fill="${c.CAVITY}"/>`)),
    // Tongue: clipped by the mouth so it never leaks over the lips.
    // 坐标镜像 frontend/src/brand.ts 的舌头椭圆，保持与 UI 标志一致。
    'tongue.png': wrap(
      lift(`<g clip-path="url(#m)"><ellipse cx="32" cy="43.5" rx="11" ry="6" fill="${c.TONGUE}"/></g>`),
      `<defs>${mouthClip}</defs>`,
    ),
    // Teeth: a white band under the upper lip, with thin gaps between the teeth.
    // 坐标镜像 frontend/src/brand.ts 的牙齿矩形，保持与 UI 标志一致。
    'teeth.png': wrap(
      lift(
        `<g clip-path="url(#m)"><rect x="18" y="31" width="28" height="4.5" rx="2.2" fill="${c.TEETH}"/>` +
          `<path d="M25 32v3M32 31.6v3.4M39 32v3" stroke="${c.CAVITY}" stroke-opacity=".2" stroke-width="1" stroke-linecap="round"/></g>`,
      ),
      `<defs>${mouthClip}</defs>`,
    ),
  };

  for (const [name, svg] of Object.entries(layers)) {
    shot(svg, path.join(ASSETS, name));
  }

  // macOS derives the tinted and clear looks from the layers; only the background
  // needs an explicit dark variant so the ivory tile does not glow in dark mode.
  const icon = {
    fill: { 'automatic-gradient': 'srgb:0.95294,0.92941,0.88235,1.00000' },
    'fill-specializations': {
      dark: { 'automatic-gradient': 'srgb:0.15294,0.14510,0.13725,1.00000' },
    },
    groups: [
      {
        layers: [
          { 'image-name': 'teeth.png', name: 'teeth' },
          { 'image-name': 'tongue.png', name: 'tongue' },
          { 'image-name': 'cavity.png', name: 'cavity' },
        ],
        shadow: { kind: 'neutral', opacity: 0.35 },
      },
      {
        layers: [{ 'image-name': 'lips.png', name: 'lips', glass: true }],
        shadow: { kind: 'layer-color', opacity: 0.4 },
      },
    ],
    'supported-platforms': { squares: ['macOS'] },
  };
  fs.writeFileSync(path.join(ICON_DIR, 'icon.json'), `${JSON.stringify(icon, null, 2)}\n`);

  // Compile: Assets.car carries the four looks, AppIcon.icns covers Finder and older macOS.
  const compileDir = path.join(TMP, 'compiled');
  fs.rmSync(compileDir, { recursive: true, force: true });
  fs.mkdirSync(compileDir, { recursive: true });
  execFileSync(
    'xcrun',
    [
      'actool',
      ICON_DIR,
      '--compile',
      compileDir,
      '--platform',
      'macosx',
      '--minimum-deployment-target',
      '26.0',
      '--app-icon',
      'AppIcon',
      '--output-partial-info-plist',
      path.join(compileDir, 'partial.plist'),
    ],
    { stdio: ['ignore', 'ignore', 'pipe'] },
  );

  for (const name of ['Assets.car', 'AppIcon.icns']) {
    const from = path.join(compileDir, name);
    if (!fs.existsSync(from)) throw new Error(`actool did not write ${name}`);
    fs.copyFileSync(from, path.join(OUT, name));
  }
  console.log('icon compiled:', path.join(OUT, 'Assets.car'), path.join(OUT, 'AppIcon.icns'));

  if (!process.argv.includes('--review')) return;

  if (!ICTOOL) {
    console.warn('未找到 ictool（Icon Composer），跳过 --review 预览导出；编译产物已生成。');
    return;
  }

  fs.rmSync(REVIEW, { recursive: true, force: true });
  fs.mkdirSync(REVIEW, { recursive: true });
  const renders = [
    ['default-256', 'Default', 256, 2],
    ['dark-256', 'Dark', 256, 2],
    ['tinted-256', 'TintedDark', 256, 2],
    ['clear-256', 'ClearLight', 256, 2],
    ['default-32', 'Default', 32, 2],
    ['default-16', 'Default', 16, 2],
  ];
  for (const [name, rendition, size, scale] of renders) {
    execFileSync(
      ICTOOL,
      [
        ICON_DIR,
        '--export-image',
        '--output-file',
        path.join(REVIEW, `${name}.png`),
        '--platform',
        'macOS',
        '--rendition',
        rendition,
        '--width',
        String(size),
        '--height',
        String(size),
        '--scale',
        String(scale),
      ],
      { stdio: ['ignore', 'ignore', 'pipe'] },
    );
  }
  console.log('review renders:', REVIEW);
}

main();
