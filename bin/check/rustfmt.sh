#!/bin/bash
set -Eeuo pipefail

cargo fmt --all -- --check
cargo fmt --manifest-path packages/hurlui/Cargo.toml --all -- --check

