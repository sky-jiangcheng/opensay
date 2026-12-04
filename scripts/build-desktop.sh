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

info "构建前端"
(cd "$FRONTEND" && npm run build)

if ! cargo tauri --version >/dev/null 2>&1; then
  info "安装 tauri-cli（首次构建，可能耗时数分钟）"
  cargo install tauri-cli --version '^2' --locked
fi

if [ "$NO_BUNDLE" -eq 1 ]; then
  info "编译桌面 App（不打包）"
  (cd "$TAURI" && cargo build --release)
  ok "产物：$TAURI/target/release/opensay"
else
  info "打包桌面 App（dmg / msi / AppImage）"
  (cd "$TAURI" && cargo tauri build)
  BUNDLE="$TAURI/target/release/bundle"
  ok "安装包目录：$BUNDLE"
  find "$BUNDLE" -maxdepth 3 -type f \( -name '*.dmg' -o -name '*.msi' -o -name '*.AppImage' -o -name '*.deb' \) -print 2>/dev/null | while read -r f; do
    echo "  $(basename "$f")"
  done
fi
