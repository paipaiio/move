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

download() {
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL "$1" -o "$2"
    elif command -v wget >/dev/null 2>&1; then
        wget -qO "$2" "$1"
    else
        echo "Error: curl or wget is required." >&2
        exit 1
    fi
}

# Refuses to install an archive whose SHA256 does not match the release's SHA256SUMS.txt.
verify_sha256() {
    file="$1"; name="$2"; sums="$3"
    expected="$(awk -v n="$name" '$2 == n || $2 == "*" n { print $1; exit }' "$sums")"
    if [ -z "$expected" ]; then
        echo "Error: SHA256SUMS.txt 里没有 ${name} 的记录，已中止安装。" >&2
        exit 1
    fi
    if command -v sha256sum >/dev/null 2>&1; then
        actual="$(sha256sum "$file" | awk '{print $1}')"
    elif command -v shasum >/dev/null 2>&1; then
        actual="$(shasum -a 256 "$file" | awk '{print $1}')"
    else
        echo "Error: 需要 sha256sum 或 shasum 来校验下载文件，已中止安装。" >&2
        exit 1
    fi
    if [ "$(echo "$expected" | tr 'A-F' 'a-f')" != "$(echo "$actual" | tr 'A-F' 'a-f')" ]; then
        echo "Error: SHA256 校验失败（预期 ${expected}，实际 ${actual}），已中止安装。" >&2
        exit 1
    fi
    echo "✓ SHA256 校验通过"
}

main() {
    target="$(detect_target)"
    archive="${BIN_NAME}-${target}.tar.gz"

    if [ "$VERSION" = "latest" ]; then
        base_url="https://github.com/${REPO}/releases/latest/download"
    else
        base_url="https://github.com/${REPO}/releases/download/${VERSION}"
    fi
    url="${base_url}/${archive}"

    echo "Move 安装计划:"
    echo "  目标平台: ${target}"
    echo "  安装版本: ${VERSION}"
    echo "  安装位置: ${INSTALL_DIR}/${BIN_NAME}"
    echo ""

    confirm_install

    mkdir -p "$INSTALL_DIR"
    tmp_dir="$(mktemp -d "$INSTALL_DIR/.move-install.XXXXXXXX")"
    trap 'rm -rf "$tmp_dir"' EXIT

    download "${base_url}/SHA256SUMS.txt" "${tmp_dir}/SHA256SUMS.txt"
    echo "Downloading ${url}..."
    download "$url" "${tmp_dir}/${archive}"
    verify_sha256 "${tmp_dir}/${archive}" "$archive" "${tmp_dir}/SHA256SUMS.txt"

    tar -xzf "${tmp_dir}/${archive}" -C "$tmp_dir"
    chmod +x "${tmp_dir}/${BIN_NAME}"
    installed_ver="$("${tmp_dir}/${BIN_NAME}" --version)" || {
        echo "下载的 Move 无法在当前系统运行，已取消安装，原版本未改动。" >&2
        exit 1
    }
    mv "${tmp_dir}/${BIN_NAME}" "${INSTALL_DIR}/${BIN_NAME}"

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
