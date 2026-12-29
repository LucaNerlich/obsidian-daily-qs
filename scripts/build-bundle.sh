#!/usr/bin/env bash
# Reproducibly build the bundled backends and record their hashes.
#
# Reproducibility flags live in scripts/bundle-env.sh.
#
# Usage: scripts/build-bundle.sh [target-triple]
#   With no argument, builds all supported targets; otherwise only that one.
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/bundle-env.sh" "$@"
bundle_env "${targets[@]}"

for target in "${targets[@]}"; do
  cargo build --release --locked --target "$target"
done

bin_dir="$repo_root/omarchy/bin"
install -d "$bin_dir"
for target in "${targets[@]}"; do
  arch="${target%%-*}"
  src="$repo_root/target/$target/release/obsidian-daily-qs"
  dst="$bin_dir/obsidian-daily-qs-$arch"
  install -Dm755 "$src" "$dst"
  (
    cd "$bin_dir"
    sha256sum "obsidian-daily-qs-$arch" > "obsidian-daily-qs-$arch.sha256"
  )
done

srcid="$("$repo_root/scripts/bundle-source-id.sh")"
printf '%s  src Cargo.toml Cargo.lock rust-toolchain.toml\n' "$srcid" > "$bin_dir/obsidian-daily-qs.srcid"

echo "bundled:"
for target in "${targets[@]}"; do
  arch="${target%%-*}"
  sha256sum "$bin_dir/obsidian-daily-qs-$arch"
done
echo "source-id: $srcid"
