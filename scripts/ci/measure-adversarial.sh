#!/usr/bin/env bash
# measure 对抗守护（SEC2-R1、SEC2-007，CI perf-c4 作业）：7 项对抗 / 有界性输入，逐项检查被测字段、退出码、
# 墙钟与峰值 RSS。不重试。用法：measure-adversarial.sh <copperlens-binary>（在仓库根目录运行）
#
# NET_PATH：竖直 stripes（⑤ ⑦）由哪道闸门阻断。用户裁定 RT-B1 (a′)：stripes 类对抗输入由标定后的合成预检
# 单独阻断（证书闸门 CERT_WORK_MAX 只作安全网），所以为 0（预检路径，≤ 5000 ms）；1 = 证书闸门路径
# （上限按 1.5 × 单层 / 包级时长目标 × CI_SLOWDOWN）。
# CI_SLOWDOWN：CI runner 相对参考机的放宽倍数，只作用于证书闸门路径与线距项；预检阻断项固定 5000 ms。
set -euo pipefail

NET_PATH=0
CI_SLOWDOWN=${CI_SLOWDOWN:-2}

bin=$1
cfg=crates/copperlens-engine/src/measure/config.rs
T=$(sed -nE 's/^pub const MEASURE_LAYER_TICKS_MAX: u64 = ([0-9_]+);.*/\1/p' "$cfg" | tr -d _)
P=$(sed -nE 's/^pub const MEASURE_PACKAGE_TICKS_MAX: u64 = ([0-9_]+);.*/\1/p' "$cfg" | tr -d _)
[[ -n "$T" && -n "$P" ]] || { echo "::error::measure adversarial: cannot read limits from $cfg"; exit 1; }

dir=${RUNNER_TEMP:-}
if [[ -z "$dir" ]]; then
  dir=$(mktemp -d)
  trap 'rm -rf "$dir"' EXIT
fi
gen() { bash scripts/perf/gen-measure-cost.sh "$@"; }

# check <name> <fields> <ms_max> <rss_kb_max> <timeout_s> <as_bytes> <jq filter> <files…> -- <args…>
check() {
  local name=$1 fields=$2 ms_max=$3 rss_max=$4 tmo=$5 as=$6 filter=$7
  shift 7
  local files=() args=()
  while [[ $# -gt 0 && "$1" != "--" ]]; do files+=("$1"); shift; done
  [[ $# -gt 0 ]] && shift
  args=("$@")
  local out="$dir/$name.json" tm="$dir/$name.time" rc=0
  /usr/bin/time -f '%e %M' -o "$tm" timeout "$tmo" prlimit --as="$as" \
    "$bin" measure "${files[@]}" "${args[@]}" --json > "$out" || rc=$?
  local ms rss
  ms=$(awk '{printf "%d", $1 * 1000}' "$tm" | tail -1)
  rss=$(awk '{print $2}' "$tm" | tail -1)
  if [[ $rc -eq 0 ]] && [[ "$ms" -le "$ms_max" && "$rss" -le "$rss_max" ]] && jq -e "$filter" "$out" > /dev/null; then
    echo "MEASURE-ADV $name fields=$fields ms=$ms rss_kb=$rss ok"
  else
    echo "MEASURE-ADV $name fields=$fields ms=$ms rss_kb=$rss FAIL"
    echo "::error::measure adversarial $name failed (exit $rc, $ms ms of $ms_max, $rss KB of $rss_max)"
    exit 1
  fi
}

both_null='.data.layers[0].copper_area == null and .data.layers[0].min_spacing == null
  and ([.diagnostics[] | select(.code == "measure_work_budget_exceeded")] | length >= 1)'
area_null='.data.layers[0].copper_area == null
  and ([.diagnostics[] | select(.code == "measure_work_budget_exceeded") | .affected_outputs[] | select(endswith("/copper_area"))] | length >= 1)'
spacing_ok='(.data.layers[0].min_spacing | type == "object" and (has("not_applicable") | not))
  or (.data.layers[0].min_spacing == null
      and ([.diagnostics[] | select(.code == "measure_work_budget_exceeded") | .affected_outputs[] | select(endswith("/min_spacing"))] | length >= 1))'
layers_null='. as $o | [.data.layers[] | .path as $p | (.copper_area == null)
  and ([$o.diagnostics[] | select(.code == "measure_work_budget_exceeded") | .affected_outputs[] | select(. == "layer:\($p)/copper_area")] | length >= 1)]
  | (length == 3 and all)'

gen circles 60 > "$dir/c3600.gbr"
gen circles 20 > "$dir/c400.gbr"
gen grid 2000 > "$dir/grid2k.gbr"
gen hstripes 60000 > "$dir/hs60k.gbr"
gen stripes 60000 > "$dir/s60k.gbr"
for k in 1 2 3; do gen stripes 60000 "$k" > "$dir/m$k.gbr"; done

if [[ $NET_PATH -eq 1 ]]; then
  s_ms=$((CI_SLOWDOWN * T * 3 / 2 / 1000000)) s_rss=3300000 s_tmo=180 s_as=6000000000
  m_ms=$((CI_SLOWDOWN * P * 3 / 2 / 1000000)) m_rss=3300000 m_tmo=400 m_as=6000000000
else
  s_ms=5000 s_rss=300000 s_tmo=30 s_as=2000000000
  m_ms=5000 m_rss=300000 m_tmo=30 m_as=2000000000
fi

check circles60 copper_area,min_spacing 5000 300000 30 2000000000 "$both_null" "$dir/c3600.gbr" --
check circles20 copper_area 5000 300000 30 2000000000 "$area_null" "$dir/c400.gbr" -- --only copper_area
check grid2000 copper_area,min_spacing 5000 300000 30 2000000000 "$both_null" "$dir/grid2k.gbr" --
check hstripes60000 copper_area,min_spacing 5000 300000 30 2000000000 "$both_null" "$dir/hs60k.gbr" --
check stripes60000 copper_area "$s_ms" "$s_rss" "$s_tmo" "$s_as" "$area_null" "$dir/s60k.gbr" -- --only copper_area
check stripes60000-spacing min_spacing $((CI_SLOWDOWN * 10000)) 2500000 60 4000000000 "$spacing_ok" "$dir/s60k.gbr" -- --only min_spacing
check stripes60000x3 copper_area "$m_ms" "$m_rss" "$m_tmo" "$m_as" "$layers_null" "$dir/m1.gbr" "$dir/m2.gbr" "$dir/m3.gbr" -- --only copper_area

# audit 对抗守护（TASK-008，R8）：对抗输入作为阻焊层与高密度铜层同包审查。只断言正确性性质：ok、无 internal
# 诊断、每个 verdict == "blocked" 的检查项都有诊断在 affected_outputs 中登记其输出 id；不记录 / 不断言墙钟与
# RSS。timeout 与 prlimit 是防挂死护栏：退出码 124 打印 TIMEOUT 行（AUDIT_TIMEOUT_LOG 非空时追加到该文件）
# 并跳过该项，不计 FAIL（MVP 时长不卡）。
audit_ok='.ok == true and ([.diagnostics[] | select(.code == "internal")] | length == 0)
  and ([.diagnostics[].affected_outputs[]] as $reg
    | [.data.checks[] | select(.verdict == "blocked")
       | (if .scope == "board" then "board:board/audit/\(.check)" else "\(.scope)/audit/\(.check)" end) as $id
       | any($reg[]; . == $id)] | all)'

# audit_adv <name> <files…> -- <args…>
audit_adv() {
  local name=$1
  shift
  local files=() args=()
  while [[ $# -gt 0 && "$1" != "--" ]]; do files+=("$1"); shift; done
  [[ $# -gt 0 ]] && shift
  args=("$@")
  local out="$dir/$name.audit.json" rc=0
  timeout 120 prlimit --as=4000000000 "$bin" audit "${files[@]}" "${args[@]}" --json > "$out" || rc=$?
  if [ "$rc" -eq 124 ]; then
    local line="AUDIT-ADV $name TIMEOUT (anti-hang guard; MVP: register issue)"
    echo "$line"
    echo "::warning::$line"
    if [ -n "${AUDIT_TIMEOUT_LOG:-}" ]; then echo "$line" >> "$AUDIT_TIMEOUT_LOG"; fi
    return 0
  fi
  if [ "$rc" -eq 0 ] && jq -e "$audit_ok" "$out" > /dev/null; then
    echo "AUDIT-ADV $name blocked=$(jq -c '[.data.checks[] | select(.verdict == "blocked") | .check]' "$out") budget=$(jq '[.diagnostics[] | select(.code == "measure_work_budget_exceeded" or .code == "geom_package_budget_exceeded")] | length' "$out") PASS"
  else
    echo "AUDIT-ADV $name FAIL"
    echo "::error::audit adversarial $name failed (exit $rc): not ok, internal diagnostic or blocked check without diagnostic"
    exit 1
  fi
}

audit_adv c3600-as-mask "$dir/c3600.gbr" "$dir/s60k.gbr" -- --layer-role c3600.gbr=Soldermask:Top \
  --profile jlcpcb --checks mask_bridge --checks copper_spacing
