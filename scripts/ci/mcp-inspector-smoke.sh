#!/usr/bin/env bash
# MCP 冒烟：检查 --version，再用 MCP Inspector CLI（第三方客户端，版本写死）驱动 `copperlens mcp`：
# tools/list（--strict：工具 schema 有可移植性错误时 Inspector 以退出码 6 结束）列出全部 7 个工具，
# tools/call pcb_audit 返回 isError:true 的 unsupported_command（Inspector 退出码 5 = TOOL_ERROR）。
# Inspector 版本取自 TASK-006 执行时的 `npm view @modelcontextprotocol/inspector version`；
# 它要求 node ^22.23.4 || ^24.22.1 || >=26.12.1。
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

INSPECTOR="@modelcontextprotocol/inspector@2.19.0"

inspector() {
  npx -y "$INSPECTOR" --cli target/debug/copperlens mcp "$@"
}

tools="$(inspector --method tools/list --strict)"
for tool in pcb_inspect pcb_query pcb_measure pcb_render pcb_audit pcb_diff pcb_annotate; do
  if ! grep -q "\"name\": \"$tool\"" <<<"$tools"; then
    echo "tools/list does not list $tool:" >&2
    echo "$tools" >&2
    exit 1
  fi
done
echo "ok: $INSPECTOR tools/list --strict lists the 7 pcb_* tools"

if call="$(inspector --method tools/call --tool-name pcb_audit --tool-args-json '{"inputs":["x.gbr"]}')"; then
  status=0
else
  status=$?
fi
if [ "$status" -ne 5 ] || ! grep -q '"error_code": "unsupported_command"' <<<"$call"; then
  echo "tools/call pcb_audit: expected isError:true (Inspector exit 5) with unsupported_command, got exit $status:" >&2
  echo "$call" >&2
  exit 1
fi
echo "ok: $INSPECTOR tools/call pcb_audit -> isError:true unsupported_command"
