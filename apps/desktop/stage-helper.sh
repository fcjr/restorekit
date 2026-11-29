#!/usr/bin/env bash
# Build the privileged DFU helper and stage it as a Tauri externalBin sidecar,
# named with the host target triple (what Tauri expects). Run before
# `pnpm tauri dev` / `pnpm tauri build`.
set -euo pipefail
cd "$(dirname "$0")"

triple="$(rustc -Vv | awk '/^host:/ {print $2}')"
cargo build --release -p helper --manifest-path ../../Cargo.toml
# Wherever cargo put it: CARGO_TARGET_DIR or a configured target-dir moves it
# out of ../../target, which would otherwise stage a stale helper.
target_dir="$(cargo metadata --format-version 1 --no-deps --manifest-path ../../Cargo.toml |
  node -e 'let s = ""; process.stdin.on("data", (d) => (s += d)).on("end", () => console.log(JSON.parse(s).target_directory))')"
# MSYS2 (Windows): cargo reports a C:\ path.
if command -v cygpath >/dev/null; then target_dir="$(cygpath -u "$target_dir")"; fi

# Tauri names sidecars with the target triple and the host's executable
# extension — `.exe` on Windows, none elsewhere.
ext=""
case "$triple" in *windows*) ext=".exe" ;; esac

mkdir -p src-tauri/binaries
cp "${target_dir}/release/helper${ext}" \
  "src-tauri/binaries/helper-${triple}${ext}"
echo "staged helper-${triple}${ext}"

# The npm-distributed Tauri CLI is an MSVC build and resolves sidecar names
# from its own compiled-in triple, not the active toolchain's host triple —
# so a GNU-toolchain build still gets asked for the -msvc name at bundle
# time. The suffix only selects the source file (the bundle ships a plain
# helper.exe), so stage the same binary under both names.
if [[ "$triple" == *-windows-gnullvm ]]; then
  alt="${triple%-gnullvm}-msvc"
  cp "${target_dir}/release/helper${ext}" \
    "src-tauri/binaries/helper-${alt}${ext}"
  echo "staged helper-${alt}${ext}"
fi
