#!/usr/bin/env bash
set -euo pipefail

OUTPUT_DIR="${OUTPUT_DIR:-outputs}"
mkdir -p "$OUTPUT_DIR/bin"

export CARGO_TERM_COLOR="${CARGO_TERM_COLOR:-always}"
export CARGO_INCREMENTAL=0
export CARGO_PROFILE_RELEASE_LTO=off
export CARGO_PROFILE_RELEASE_DEBUG=0
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export CARGO_PROFILE_RELEASE_STRIP=symbols

if [[ "$(uname -s)" == "Linux" ]] && command -v ld.lld >/dev/null 2>&1; then
  # Preserve flags from .cargo/config.toml because RUSTFLAGS overrides target rustflags.
  export RUSTFLAGS="-C symbol-mangling-version=v0 --cfg tokio_unstable -C link-arg=-fuse-ld=lld ${RUSTFLAGS:-}"
fi

{
  echo "==> Rust toolchain"
  rustc --version
  cargo --version

  echo "==> Building benchpress and cli (release)"
  cargo build --release --locked -p zed --bin benchpress
  cargo build --release --locked -p cli --bin cli

  cp target/release/benchpress "$OUTPUT_DIR/bin/benchpress"
  cp target/release/cli "$OUTPUT_DIR/bin/cli"

  echo "==> Built artifacts"
  ls -lh "$OUTPUT_DIR/bin/benchpress" "$OUTPUT_DIR/bin/cli"
  (
    cd "$OUTPUT_DIR/bin"
    sha256sum benchpress cli > ../checksums.txt
  )
  cat "$OUTPUT_DIR/checksums.txt"
} 2>&1 | tee "$OUTPUT_DIR/build.log"
