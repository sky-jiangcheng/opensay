/**
 * Build the macOS/iOS layered app icon (Icon Composer `.icon`) from the Bantora plate.
 *
 * Usage:
 *   node scripts/build-appicon.mjs            # render layers + compile Assets.car / AppIcon.icns
 *   node scripts/build-appicon.mjs --review   # also export the four looks into /tmp/appicon-review
 *
 * The artwork is the full-bleed plate (brand/bantora-appicon-source.png): the
 * flat trust-blue plate with the reversed three-bar mark. macOS renders the rounded mask, the
 * Liquid Glass highlights, the shadow and the dark / tinted / clear looks itself,
 * so the document carries one flat full-bleed layer, no tile of its own.
 *
 * NOTE: never emit `supported-platforms: { squares: ['macOS'] }` here. That key opts
 * macOS into the full-bleed SQUARE shape (sharp corners, no system margin), which is
 * exactly the "icon looks like a cube" bug; omitting it keeps the default rounded
 * squircle where macOS masks the plate and adds the margin itself.
 *
 * The flat platform icons (Windows store, Linux, Android, iOS) are produced by
 * scripts/render-brand.mjs from the same source.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const ICON_DIR = path.join(ROOT, 'src-tauri/icons/AppIcon.icon');
const ASSETS = path.join(ICON_DIR, 'Assets');
const OUT = path.join(ROOT, 'src-tauri/icons');
const SOURCE = path.join(ROOT, 'brand/bantora-appicon-source.png');
const TMP = '/tmp/appicon';
const REVIEW = '/tmp/appicon-review';
/**
 * Icon Composer 的 `ictool` 只用于 `--review` 导出预览。Xcode 把它放在不同
 * 位置（独立安装 / Xcode 内嵌），按候选路径探测，避免相对拼接出错。
 */
const ICTOOL = [
  '/Applications/Icon Composer.app/Contents/Executables/ictool',
  '/Applications/Xcode.app/Contents/Applications/Icon Composer.app/Contents/Executables/ictool',
  '/Applications/Xcode.app/Contents/Developer/usr/bin/ictool',
].find((p) => fs.existsSync(p)) ?? '';

/** 底板主色信心蓝（#0F62FE）：满幅图层盖在上面，fill 只兜底与暗色回退。
 *  脚本常量必须与提交的 icon.json 同色，否则每次构建都会把底色重生成别的颜色。 */
const CREAM = 'srgb:0.05882,0.38431,0.99608,1.00000';
/** Dark-mode fill（更深的品牌蓝，压住 Dock 上的发光） */
const CREAM_DARK = 'srgb:0.03922,0.24706,0.72157,1.00000';

function main() {
  fs.mkdirSync(TMP, { recursive: true });
  fs.mkdirSync(ASSETS, { recursive: true });
  if (!fs.existsSync(SOURCE)) {
    throw new Error(`missing mascot source: ${SOURCE} (see brand/prompts/prompt_D_appsource.txt)`);
  }

  // The plate is already a 1024px full-bleed render; keep the resolution as-is.
  const mascot = path.join(ASSETS, 'plate.png');
  execFileSync('sips', ['-z', '1024', '1024', SOURCE, '--out', mascot], { stdio: 'ignore' });

  // macOS derives the tinted and clear looks from the layers; only the background
  // needs an explicit dark variant so the ivory tile does not glow in dark mode.
  const icon = {
    fill: { 'automatic-gradient': CREAM },
    'fill-specializations': {
      dark: { 'automatic-gradient': CREAM_DARK },
    },
    groups: [
      {
        layers: [{ 'image-name': 'plate.png', name: 'plate' }],
      },
    ],
    // Deliberately no `supported-platforms.squares`: macOS must keep the default
    // rounded shape so the system mask + margin render (see header NOTE).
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
