#!/usr/bin/env bash
# Local source install. No package-manager changes or elevated permissions.
set -euo pipefail
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
install_prefix="${PREFIX:-${HOME}/.local}"
build_binary=true
usage() {
    printf '%s\n' 'Usage: ./install.sh [--prefix DIR] [--no-build]' \
        'Builds the locked Rust release and installs typing into DIR/bin.' \
        'Default: PREFIX environment variable or $HOME/.local.' \
        'Requires Rust 1.88+, Cargo, and a C compiler for bundled SQLite.' \
        'No sudo or ncurses is needed. Windows: cargo build --release --locked.'
}
while (($#)); do
    case "$1" in
        --prefix) (($# >= 2)) || { usage >&2; exit 2; }; install_prefix="$2"; shift 2 ;;
        --no-build) build_binary=false; shift ;;
        --help|-h) usage; exit 0 ;;
        *) printf 'Unknown option: %s\n' "$1" >&2; usage >&2; exit 2 ;;
    esac
done
[[ -n "$install_prefix" ]] || { printf 'Install prefix must not be empty.\n' >&2; exit 2; }
if "$build_binary"; then
    command -v cargo >/dev/null || { printf 'Cargo is required. Install Rust from https://rustup.rs.\n' >&2; exit 1; }
    (cd -- "$SCRIPT_DIR" && cargo build --release --locked -p typing-app)
fi
build_dir="${CARGO_TARGET_DIR:-${SCRIPT_DIR}/target}"
[[ "$build_dir" == /* ]] || build_dir="${SCRIPT_DIR}/${build_dir}"
binary="${build_dir}/release/typing"
[[ -x "$binary" ]] || { printf 'Release binary missing: %s\n' "$binary" >&2; exit 1; }
mkdir -p -- "$install_prefix/bin"
install -m 755 "$binary" "$install_prefix/bin/typing"
printf 'Installed %s\n' "$install_prefix/bin/typing"
printf 'Add %s to PATH if needed. Bundled language assets require no extra files.\n' "$install_prefix/bin"
