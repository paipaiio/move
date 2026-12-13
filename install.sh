#!/usr/bin/env sh
set -eu

REPO="paipaiio/move"
BIN_NAME="move"
INSTALL_DIR="${MOVE_INSTALL_DIR:-$HOME/.local/bin}"
VERSION="${MOVE_VERSION:-latest}"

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

main() {
    target="$(detect_target)"
    archive="${BIN_NAME}-${target}.tar.gz"

    if [ "$VERSION" = "latest" ]; then
        url="https://github.com/${REPO}/releases/latest/download/${archive}"
    else
        url="https://github.com/${REPO}/releases/download/${VERSION}/${archive}"
    fi

    tmp_dir="$(mktemp -d)"
    trap 'rm -rf "$tmp_dir"' EXIT

    echo "Installing Move (${VERSION}) for ${target}..."
    echo "Downloading ${url}"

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

    echo ""
    echo "Move installed successfully to: ${INSTALL_DIR}/${BIN_NAME}"

    case ":${PATH}:" in
        *":${INSTALL_DIR}:"*)
            echo "Run 'move doctor' or 'move scan --tui' to get started."
            ;;
        *)
            echo ""
            echo "Add the following line to your shell profile (~/.zshrc or ~/.bashrc):"
            echo "  export PATH=\"${INSTALL_DIR}:\$PATH\""
            ;;
    esac
}

main "$@"
