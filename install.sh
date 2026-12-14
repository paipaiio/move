#!/usr/bin/env sh
set -eu

REPO="paipaiio/move"
BIN_NAME="move"
INSTALL_DIR="${MOVE_INSTALL_DIR:-$HOME/.local/bin}"
VERSION="${MOVE_VERSION:-latest}"
AUTO_YES="${MOVE_YES:-0}"

for arg in "$@"; do
    case "$arg" in
        -y|--yes) AUTO_YES=1 ;;
    esac
done

detect_target() {
    os="$(uname -s)"
    arch="$(uname -m)"

    case "$os" in
        Darwin) os_part="apple-darwin" ;;
        Linux)  os_part="unknown-linux-gnu" ;;
        *)
            echo "Error: unsupported OS '$os'. Use install.ps1 on Windows." >&2
            exit 1
            ;;
    esac

    case "$arch" in
        x86_64|amd64)  arch_part="x86_64" ;;
        arm64|aarch64) arch_part="aarch64" ;;
        *)
            echo "Error: unsupported CPU architecture '$arch'." >&2
            exit 1
            ;;
    esac

    echo "${arch_part}-${os_part}"
}

confirm_install() {
    if [ "$AUTO_YES" = "1" ]; then
        return 0
    fi

    if [ ! -r /dev/tty ]; then
        echo "Non-interactive shell detected. Set MOVE_YES=1 (or pass -y) to confirm installation." >&2
        exit 1
    fi

    printf "确认开始安装 Move 吗？ [y/N]: " >/dev/tty
    read -r answer </dev/tty || answer=""
    case "$answer" in
        y|Y|yes|YES|Yes) return 0 ;;
        *)
            echo "已取消安装（未对系统做任何改动）。"
            exit 0
            ;;
    esac
}

main() {
    target="$(detect_target)"
    archive="${BIN_NAME}-${target}.tar.gz"

    if [ "$VERSION" = "latest" ]; then
        url="https://github.com/${REPO}/releases/latest/download/${archive}"
    else
        url="https://github.com/${REPO}/releases/download/${VERSION}/${archive}"
    fi

    echo "Move 安装计划:"
    echo "  目标平台: ${target}"
    echo "  安装版本: ${VERSION}"
    echo "  安装位置: ${INSTALL_DIR}/${BIN_NAME}"
    echo ""

    confirm_install

    tmp_dir="$(mktemp -d)"
    trap 'rm -rf "$tmp_dir"' EXIT

    echo "Downloading ${url}..."

    if command -v curl >/dev/null 2>&1; then
        curl -fsSL "$url" -o "${tmp_dir}/${archive}"
    elif command -v wget >/dev/null 2>&1; then
        wget -qO "${tmp_dir}/${archive}" "$url"
    else
        echo "Error: curl or wget is required." >&2
        exit 1
    fi

    tar -xzf "${tmp_dir}/${archive}" -C "$tmp_dir"
    mkdir -p "$INSTALL_DIR"
    mv "${tmp_dir}/${BIN_NAME}" "${INSTALL_DIR}/${BIN_NAME}"
    chmod +x "${INSTALL_DIR}/${BIN_NAME}"

    installed_ver="$("${INSTALL_DIR}/${BIN_NAME}" --version 2>/dev/null || echo "${BIN_NAME}")"
    echo ""
    echo "✓ ${installed_ver} 已安装至: ${INSTALL_DIR}/${BIN_NAME}"

    case ":${PATH}:" in
        *":${INSTALL_DIR}:"*)
            echo "运行 'move doctor' 或 'move scan --tui' 开始使用（后续更新直接运行 'move update'）。"
            ;;
        *)
            echo ""
            echo "请将以下路径加入 ~/.zshrc 或 ~/.bashrc："
            echo "  export PATH=\"${INSTALL_DIR}:\$PATH\""
            ;;
    esac
}

main "$@"
