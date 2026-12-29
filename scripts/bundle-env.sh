#!/usr/bin/env bash
# Reproducibility environment shared by scripts/build-bundle.sh and
# scripts/verify-bundle.sh.
#
# Byte-for-byte reproducibility depends on both scripts exporting the exact
# same flags. The remap-path-prefix entries keep the checkout path and the
# cargo registry path out of the artifact, and rust-lld lets a musl build work
# on a host that has no musl gcc cross toolchain.
#
# Usage: source this file with the caller's arguments. It sets `repo_root`,
# `cargo_home` and `targets` (the given triple, or every supported one) and
# changes into `repo_root`. Before building, call:
#   bundle_env <target-triple>...
repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
targets=("x86_64-unknown-linux-musl" "aarch64-unknown-linux-musl")
if [[ $# -gt 0 ]]; then targets=("$1"); fi
cd "$repo_root"

bundle_env() {
  # Same literal layout as the original inline blocks: the backslash-newline
  # is a line continuation, so the value is "<pre> --remap... --remap...".
  export RUSTFLAGS="${RUSTFLAGS:-} \
  --remap-path-prefix=${cargo_home}/registry/src=./registry/src \
  --remap-path-prefix=${repo_root}=."

  local target normalized linker_var
  for target in "$@"; do
    normalized="${target^^}"
    normalized="${normalized//-/_}"
    linker_var="CARGO_TARGET_${normalized}_LINKER"
    # `export`, not `declare -x`: inside a function `declare` would create a
    # function-local variable and the linker would silently stay unset.
    if [[ -z "${!linker_var:-}" ]]; then
      export "$linker_var"="rust-lld"
    fi
  done
}
