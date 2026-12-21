#!/usr/bin/env bash
# GAP-1（决策 2）：证书端到端延迟守护。用法：perf-c4.sh <copperlens-binary> <gerber-file> <budget-ms>
# 预热 1 次（不计时），再计时 3 次 `measure --only copper_area --json` 取中位数；每次都断言
# 结果仍为 certified 且不 uncertain（不以降级换速度，违反时 exit 1）。中位数超过预算（constraint 001）
# 只发 ::warning 不阻断：GitHub runner 同码波动约 ±30%，绝对阈值会误报（ISS-20261218-002），
# 改为同 runner 相对 A/B 判定前延迟只作观测。
set -euo pipefail

bin=$1 file=$2 budget=$3
out="$(mktemp)"
trap 'rm -f "$out"' EXIT

check() {
  jq -e '.ok == true and .status == "ok"
    and .data.layers[0].copper_area.area_mm2.bound_kind == "certified"
    and .data.layers[0].copper_area.uncertain == false' "$out" > /dev/null || {
    echo "::error::perf-c4 output changed"
    exit 1
  }
}

"$bin" measure "$file" --only copper_area --json > "$out"
check

runs=()
for _ in 1 2 3; do
  t0=$(date +%s%N)
  "$bin" measure "$file" --only copper_area --json > "$out"
  t1=$(date +%s%N)
  check
  runs+=($(((t1 - t0) / 1000000)))
done

median=$(printf '%s\n' "${runs[@]}" | sort -n | sed -n 2p)
echo "PERF-C4 median_ms=$median runs_ms=$(IFS=,; echo "${runs[*]}") budget_ms=$budget"
if [ "$median" -gt "$budget" ]; then
  echo "::warning::copper_area on the GAP-1 corpus took $median ms (median of 3), over the $budget ms budget (constraint 001; non-blocking, see ISS-20261218-002)"
fi
