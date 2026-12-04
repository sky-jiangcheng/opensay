#!/usr/bin/env bash
# 一键安装 OpenSay CLI 到本机。
#
#   ./scripts/install-cli.sh              # 从当前源码安装到 ~/.local/bin
#   ./scripts/install-cli.sh --uninstall  # 卸载
#   OPENSAY_INSTALL_DIR=~/.local/bin ./scripts/install-cli.sh
#
# 不做 sudo、不改系统目录；目录不存在则创建。

set -euo pipefail

NAME=opensay
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_DIR="${OPENSAY_INSTALL_DIR:-$HOME/.local/bin}"
CARGO_ROOT="$(dirname "$BIN_DIR")"
VERSION="$(grep -m1 '^version' "$ROOT/cli/Cargo.toml" | cut -d'"' -f2)"

info() { printf '\033[1;34m==>\033[0m %s\n' "$*"; }
ok()   { printf '\033[1;32m✓\033[0m %s\n' "$*"; }
fail() { printf '\033[1;31m✗\033[0m %s\n' "$*" >&2; exit 1; }

uninstall() {
  info "卸载 ${NAME}"
  [ -e "$BIN_DIR/$NAME" ] || { echo "未找到 $BIN_DIR/${NAME}，无需卸载"; return 0; }
  rm -f "$BIN_DIR/$NAME"
  ok "已删除 $BIN_DIR/$NAME"
  echo "配置文件保留在 ${XDG_CONFIG_HOME:-$HOME/.config}/opensay/（如需清除请手动删除）"
}

case "${1:-}" in
  --uninstall) uninstall; exit 0 ;;
  "") ;;
  *) fail "未知参数: $1（仅支持 --uninstall）" ;;
esac

command -v cargo >/dev/null 2>&1 || fail "需要 Rust/Cargo：https://rustup.rs"

info "从源码安装 ${NAME} v${VERSION}"
mkdir -p "$BIN_DIR"

CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/.target-install}" \
  cargo install --path "$ROOT/cli" --root "$CARGO_ROOT" --force

ok "已安装到 $BIN_DIR/$NAME"

if [[ ":$PATH:" != *":$BIN_DIR:"* ]]; then
  echo
  echo "提示：$BIN_DIR 不在 PATH 中，把下面这行加到 ~/.zshrc 或 ~/.bashrc："
  echo "  export PATH=\"$BIN_DIR:\$PATH\""
fi

echo
echo "下一步："
echo "  $NAME          # 首次启动会引导配置 provider"
echo "  $NAME --help   # 查看用法"
