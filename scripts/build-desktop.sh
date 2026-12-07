#!/usr/bin/env bash
# 一键构建 OpenSay 桌面 App（Tauri v2）。
#
#   ./scripts/build-desktop.sh              # 构建并安装 tauri-cli（如缺失）
#   ./scripts/build-desktop.sh --check      # 只检查依赖，不构建
#   ./scripts/build-desktop.sh --no-bundle  # 只编译，不打包 dmg/msi/AppImage
#
# 产物：src-tauri/target/release/bundle/

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
FRONTEND="$ROOT/frontend"
TAURI="$ROOT/src-tauri"
CHECK_ONLY=0
NO_BUNDLE=0

info() { printf '\033[1;34m==>\033[0m %s\n' "$*"; }
warn() { printf '\033[1;33m!\033[0m %s\n' "$*" >&2; }
ok()   { printf '\033[1;32m✓\033[0m %s\n' "$*"; }
fail() { printf '\033[1;31m✗\033[0m %s\n' "$*" >&2; exit 1; }

for arg in "$@"; do
  case "$arg" in
    --check) CHECK_ONLY=1 ;;
    --no-bundle) NO_BUNDLE=1 ;;
    *) fail "未知参数: $arg" ;;
  esac
done

check_bin() {
  command -v "$1" >/dev/null 2>&1 || fail "缺少 $1：$2"
  ok "$1 已就绪"
}

info "检查构建依赖"
check_bin rustc "https://rustup.rs"
check_bin cargo "https://rustup.rs"
check_bin node "https://nodejs.org"
check_bin npm "随 Node 安装"

case "$(uname -s)" in
  Darwin)
    ok "平台: macOS"
    [ -x /usr/bin/xcode-select ] || fail "缺少 Xcode 命令行工具：xcode-select --install"
    ;;
  Linux)
    ok "平台: Linux"
    echo "  提示：Linux 打包需webkit2gtk等系统库；Debian/Ubuntu 可执行："
    echo "  sudo apt install libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev"
    ;;
  MINGW*|MSYS*|CYGWIN*)
    ok "平台: Windows"
    echo "  提示：需 Visual Studio C++ 生成工具与 WebView2 Runtime"
    ;;
  *) echo "  提示：未识别平台 $(uname -s)，按 Linux 处理" ;;
esac

if [ "$CHECK_ONLY" -eq 1 ]; then
  ok "依赖检查完成"
  exit 0
fi

info "安装前端依赖"
(cd "$FRONTEND" && npm install)
# tauri build 的 beforeBuildCommand 会构建前端，这里不重复。

# macOS Dock 图标是 Icon Composer 分层图标（.icon -> Assets.car + AppIcon.icns），
# 需要 Xcode 的 actool；缺失时退回仓库里已编译好的产物。
if [ "$(uname -s)" = "Darwin" ] && [ -d "$TAURI/icons/AppIcon.icon" ]; then
  if xcrun --find actool >/dev/null 2>&1; then
    info "编译分层应用图标"
    node "$ROOT/scripts/build-appicon.mjs"
  else
    warn "缺少 actool（需完整 Xcode），沿用已编译的 Assets.car / AppIcon.icns"
  fi
fi

if ! cargo tauri --version >/dev/null 2>&1; then
  info "安装 tauri-cli（首次构建，可能耗时数分钟）"
  cargo install tauri-cli --version '^2' --locked
fi

# macOS 上 tauri-bundler 生成的 bundle_dmg.sh 与新版 hdiutil 不兼容，失败时用系统命令兜底。
make_dmg_fallback() {
  APP_NAME="$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["productName"])' "$TAURI/tauri.conf.json")"
  VERSION="$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["version"])' "$TAURI/tauri.conf.json")"
  APP_DIR="$TAURI/target/release/bundle/macos/$APP_NAME.app"
  DMG_DIR="$TAURI/target/release/bundle/dmg"
  ARCH="$(uname -m)"
  [ "$ARCH" = "arm64" ] && ARCH=aarch64

  for vol in /Volumes/dmg.*; do
    if [ -d "$vol" ]; then
      hdiutil detach "$vol" >/dev/null 2>&1 || true
    fi
  done
  rm -f "$DMG_DIR"/rw.*.dmg
  mkdir -p "$DMG_DIR"

  # 兜底路径没有 tauri 的 DMG 版面，就自己摆一个能装的：app + /Applications 软链 + 首次打开说明。
  # 只有 app 一个图标时，用户挂载后不知道往哪拖。
  STAGE="$DMG_DIR/stage"
  rm -rf "$STAGE"
  mkdir -p "$STAGE"
  cp -R "$APP_DIR" "$STAGE/"
  ln -s /Applications "$STAGE/Applications"
  cat > "$STAGE/首次打开请右键.txt" <<'README'
OpenSay 没有做 Apple 公证，首次打开会被 Gatekeeper 拦截，这是正常的。

安装：把这个窗口里的 OpenSay.app 拖到右边的 Applications 文件夹。
打开：在「应用程序」里按住 Control 点 OpenSay → 打开 → 再点一次「打开」。
      或者执行：xattr -cr /Applications/OpenSay.app
README
  hdiutil create -volname "$APP_NAME" -srcfolder "$STAGE" -ov -format UDZO \
    "$DMG_DIR/${APP_NAME}_${VERSION}_${ARCH}.dmg" >/dev/null
  rm -rf "$STAGE"
  # tauri 的 bundle_dmg.sh 失败前留下的中间镜像，一并清掉。
  rm -f "$DMG_DIR"/rw.*.dmg
  ok "已用 hdiutil 生成 dmg（含 Applications 软链与首次打开说明）"
}

if [ "$NO_BUNDLE" -eq 1 ]; then
  info "编译桌面 App（不打包）"
  (cd "$TAURI" && cargo build --release)
  ok "产物：$TAURI/target/release/opensay"
else
  info "打包桌面 App（dmg / msi / AppImage）"
  if ! (cd "$TAURI" && cargo tauri build); then
    if [ "$(uname -s)" != "Darwin" ] || [ ! -d "$TAURI/target/release/bundle/macos" ]; then
      fail "打包失败"
    fi
    warn "tauri 的 dmg 脚本与当前 macOS 不兼容，改用 hdiutil"
    make_dmg_fallback
  fi
  BUNDLE="$TAURI/target/release/bundle"
  # tauri 的 dmg 脚本失败后会留下中间镜像与挂载点，统一清掉。
  # 注意 macos/ 目录同样会留 rw.*.dmg（bundle_dmg.sh 的临时镜像），不清就是每次 +50MB。
  rm -f "$BUNDLE"/dmg/rw.*.dmg "$BUNDLE"/macos/rw.*.dmg
  for vol in /Volumes/dmg.*; do
    [ -d "$vol" ] && hdiutil detach "$vol" >/dev/null 2>&1 || true
  done
  ok "安装包目录：$BUNDLE"
  find "$BUNDLE" -maxdepth 3 -type f \( -name '*.dmg' -o -name '*.msi' -o -name '*.AppImage' -o -name '*.deb' \) -print 2>/dev/null | while read -r f; do
    echo "  $(basename "$f")"
  done
fi
