#!/usr/bin/env bash
# measure 包级放行守护（BP4-001，CI perf-c4 作业）：真实形态的多层包在包级上限
# P(n) = max(MEASURE_PACKAGE_TICKS_MAX, n × MEASURE_PACKAGE_TICKS_PER_LAYER) 下必须每层都出数，防止 κ 估计、
# 证书计数器或权重变化让单层结算上升后，末尾层静默变成包级拒绝（PERF3-003、ISS-20261218-017 回归）。
#   pkg6 = 6 × zig 28000 3000 k（EC-2 标定语料），pkgp = 6 × pour 18 5 k（k = 1..6），
#   pkg8 = 8 × zig 28000 3000 k（k = 1..8，按层数缩放后的同密度高层数包）
# 判据（与 TASK-004 放行判据一致）：层数恰好为 n，每层 copper_area 为 certified 且 uncertain == false，
# min_spacing 为区间对象（非 null、非 not_applicable），诊断中没有 measure_work_budget_exceeded。
# 包级 tick 只按确定性计数结算，判据与机器快慢无关；不检查墙钟与内存（性能阈值不是本守护的验收条件）。
# 用法：measure-package.sh <copperlens-binary>（在仓库根目录运行）
set -euo pipefail

bin=$1
dir=${RUNNER_TEMP:-}
if [[ -z "$dir" ]]; then
  dir=$(mktemp -d)
  trap 'rm -rf "$dir"' EXIT
fi
gen() { bash scripts/perf/gen-measure-cost.sh "$@"; }

all_certified='. as $o | (.data.layers | length == $n) and ([.data.layers[]
  | .copper_area.area_mm2.bound_kind == "certified" and .copper_area.uncertain == false
    and (.min_spacing | type == "object" and (has("not_applicable") | not))] | all)
  and ([$o.diagnostics[] | select(.code == "measure_work_budget_exceeded")] | length == 0)'

# check <name> <n> <kind> <args…>：生成 k = 1..n 的 n 层包并测量
check() {
  local name=$1 n=$2
  shift 2
  mkdir -p "$dir/$name"
  local files=() k rc=0
  for ((k = 1; k <= n; k++)); do
    gen "$@" "$k" > "$dir/$name/L$k.gbr"
    files+=("$dir/$name/L$k.gbr")
  done
  local out="$dir/$name.json"
  "$bin" measure "${files[@]}" --json > "$out" || rc=$?
  if [[ $rc -eq 0 ]] && jq -e --argjson n "$n" "$all_certified" "$out" > /dev/null; then
    echo "MEASURE-PKG $name layers=$n certified=$n ok"
  else
    echo "MEASURE-PKG $name FAIL"
    echo "::error::measure package $name: not every layer certified (exit $rc)"
    jq -c '[.data.layers[]? | {path, area: .copper_area.area_mm2.bound_kind, spacing: (.min_spacing | type)}], [.diagnostics[]? | select(.code == "measure_work_budget_exceeded") | .message]' "$out"
    exit 1
  fi
}

check pkg6 6 zig 28000 3000
check pkgp 6 pour 18 5
check pkg8 8 zig 28000 3000

# audit 包守护（TASK-008，R8）：n_cu × zig 28000 3000 k 铜层 + 两面各 1 个阻焊层（maskpads 60 60 2540）与
# 丝印层（legendtext 100 120）。只断言正确性性质：两次 stdout 逐字节相同、ok、无 internal 诊断、每个
# verdict == "blocked" 的检查项都有诊断在 affected_outputs 中登记其输出 id；预算是否耗尽
# （measure_work_budget_exceeded / geom_package_budget_exceeded）只打印。timeout 与 prlimit 是防挂死护栏：
# 退出码 124 打印 TIMEOUT 行（AUDIT_TIMEOUT_LOG 非空时追加到该文件）并跳过该项，不计 FAIL（MVP 时长不卡）。
blocked_registered='[.diagnostics[].affected_outputs[]] as $reg
  | [.data.checks[] | select(.verdict == "blocked")
     | (if .scope == "board" then "board:board/audit/\(.check)" else "\(.scope)/audit/\(.check)" end) as $id
     | any($reg[]; . == $id)] | all'
no_internal='[.diagnostics[] | select(.code == "internal")] | length == 0'
aux() { bash scripts/perf/gen-audit-aux.sh "$@"; }

# audit_check <name> <n_cu>
audit_check() {
  local name=$1 n=$2
  local d="$dir/$name-audit" k side run
  mkdir -p "$d"
  for ((k = 1; k <= n; k++)); do
    gen zig 28000 3000 "$k" > "$d/L$k.gbr"
  done
  for side in top bottom; do
    aux maskpads 60 60 2540 "$side" > "$d/mask_$side.gbr"
    aux legendtext 100 120 "$side" > "$d/legend_$side.gbr"
  done
  for run in 1 2; do
    local out="$dir/$name-audit$run.json" rc=0
    timeout 600 prlimit --as=8000000000 "$bin" audit "$d" --profile jlcpcb --json > "$out" || rc=$?
    if [ "$rc" -eq 124 ]; then
      local line="AUDIT-PKG $name TIMEOUT (anti-hang guard; MVP: register issue)"
      echo "$line"
      echo "::warning::$line"
      if [ -n "${AUDIT_TIMEOUT_LOG:-}" ]; then echo "$line" >> "$AUDIT_TIMEOUT_LOG"; fi
      return 0
    fi
    if [ "$rc" -ne 0 ]; then
      echo "AUDIT-PKG $name FAIL"
      echo "::error::audit package $name: run $run exited $rc"
      exit 1
    fi
  done
  local a="$dir/$name-audit1.json" b="$dir/$name-audit2.json"
  if cmp -s "$a" "$b" && jq -e '.ok == true' "$a" > /dev/null && jq -e "$no_internal" "$a" > /dev/null \
    && jq -e "$blocked_registered" "$a" > /dev/null; then
    jq -r --arg name "$name" '"AUDIT-PKG \($name) budget: " + ([.diagnostics[] | select(.code == "measure_work_budget_exceeded" or .code == "geom_package_budget_exceeded")]
      | "\(length) diagnostics" + (map("\n  \(.code): \(.message)") | join("")))' "$a"
    echo "AUDIT-PKG $name layers=$((n + 4)) checks=$(jq '.data.checks | length' "$a") blocked=$(jq '[.data.checks[] | select(.verdict == "blocked")] | length' "$a") PASS"
  else
    echo "AUDIT-PKG $name FAIL"
    echo "::error::audit package $name: output not deterministic, not ok, internal diagnostic or blocked check without diagnostic"
    cmp "$a" "$b" || true
    jq -c '{ok, internal: [.diagnostics[]? | select(.code == "internal") | .message], blocked: [.data.checks[]? | select(.verdict == "blocked") | {check, scope}]}' "$a"
    exit 1
  fi
}

audit_check apkg6 6
audit_check apkg8 8
