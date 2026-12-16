#!/usr/bin/env bash
# MCP 冒烟（初版只检查 --version）；TASK-006 在此追加 MCP Inspector CLI 调用。
set -euo pipefail

cd "$(dirname "$0")/../.."

cargo build -p copperlens --locked

version="$(target/debug/copperlens --version)"
case "$version" in
  "copperlens 0.0.0"*) echo "ok: $version" ;;
  *)
    echo "unexpected --version output: $version" >&2
    exit 1
    ;;
esac
