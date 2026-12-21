#!/usr/bin/env bash
# MCP 冒烟：检查 --version，再用 MCP Inspector CLI（第三方客户端，版本写死）驱动 `copperlens mcp`：
# tools/list（--strict：工具 schema 有可移植性错误时 Inspector 以退出码 6 结束）列出全部 7 个工具，
# tools/call（Inspector 退出码 5 = TOOL_ERROR，即 isError:true）：pcb_diff 走到真实 diff 路径，输入不存在时返回 input_not_found；
# pcb_audit 缺 profile / profile_file 返回 invalid_args；带 profile=jlcpcb 走到真实审查路径，输入不存在时返回 input_not_found。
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

# expect_tool_error <tool> <args-json> <error_code>：断言 isError:true（Inspector 退出码 5）且 error_code 一致
expect_tool_error() {
  local tool="$1" args="$2" code="$3" call status
  if call="$(inspector --method tools/call --tool-name "$tool" --tool-args-json "$args")"; then
    status=0
  else
    status=$?
  fi
  if [ "$status" -ne 5 ] || ! grep -q "\"error_code\": \"$code\"" <<<"$call"; then
    echo "tools/call $tool $args: expected isError:true (Inspector exit 5) with $code, got exit $status:" >&2
    echo "$call" >&2
    exit 1
  fi
  echo "ok: $INSPECTOR tools/call $tool $args -> isError:true $code"
}

expect_tool_error pcb_diff '{"old":["a.gbr"],"new":["b.gbr"]}' input_not_found
expect_tool_error pcb_audit '{"inputs":["x.gbr"]}' invalid_args
expect_tool_error pcb_audit '{"inputs":["x.gbr"],"profile":"jlcpcb"}' input_not_found
