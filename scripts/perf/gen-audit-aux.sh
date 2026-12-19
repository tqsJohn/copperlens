#!/usr/bin/env bash
# audit 阻焊 / 丝印层（aux 层）的守护与复测语料（TASK-008）：单层 RS-274X 写到 stdout，坐标为整数
# （4.6 格式，坐标即 nm），输出确定；与 crates/copperlens-engine/tests/audit_budget.rs 的 gen_aux 逐字节对拍。
#
#   maskpads <rows> <cols> <pitch_um> <side>   KiCad 风格 Negative 阻焊开窗层：rows × cols 网格（节距 pitch_um µm，
#                                              原点 (0,0)），(行 + 列) 为偶数处 flash R1.6 × 1.6 mm（D10），
#                                              奇数处 flash C1.0 mm（D11）
#   legendtext <rows> <chars> <side>           Positive 丝印文字层：C0.15 mm 笔画，rows 行 × chars 字，字宽 800 µm、
#                                              行高 1200 µm，每个字为固定的 5 段折线（整数 µm 偏移表，形如 "2"）
#
# side 为 top 或 bottom（FileFunction 的 Top / Bot）。
#
# 用法：bash scripts/perf/gen-audit-aux.sh <kind> <args...> > out.gbr
set -euo pipefail

usage() {
  echo "usage: $0 maskpads <rows> <cols> <pitch_um> <top|bottom> | legendtext <rows> <chars> <top|bottom>" >&2
  exit 2
}

[[ $# -ge 1 ]] || usage
kind=$1
shift
case "$kind" in
  maskpads) [[ $# -eq 4 ]] || usage ;;
  legendtext) [[ $# -eq 3 ]] || usage ;;
  *) usage ;;
esac
side=${*: -1}
case "$side" in
  top) side=Top ;;
  bottom) side=Bot ;;
  *) usage ;;
esac
nums=("${@:1:$#-1}")
for a in "${nums[@]}"; do
  [[ "$a" =~ ^[0-9]+$ && "$a" -ge 1 ]] || usage
done
a=${nums[0]} b=${nums[1]} c=${nums[2]:-0}

awk -v kind="$kind" -v side="$side" -v a="$a" -v b="$b" -v c="$c" '
BEGIN {
  print "%TF.GenerationSoftware,copperlens-gen,audit-aux,1*%"
  if (kind == "maskpads") {
    printf "%%TF.FileFunction,Soldermask,%s*%%\n", side
    print "%TF.FilePolarity,Negative*%"
    print "%FSLAX46Y46*%"
    print "%MOMM*%"
    print "%LPD*%"
    print "%ADD10R,1.600000X1.600000*%"
    print "%ADD11C,1.000000*%"
    pitch = c * 1000
    cur = -1
    for (r = 0; r < a; r++)
      for (q = 0; q < b; q++) {
        d = 10 + (r + q) % 2
        if (d != cur) {
          printf "D%d*\n", d
          cur = d
        }
        printf "X%dY%dD03*\n", q * pitch, r * pitch
      }
  } else {
    # 字形 "2" 的 6 个点（µm，相对字原点）：上横、右竖、中横、左竖、下横
    split("0 600 600 0 0 600", gx, " ")
    split("1000 1000 500 500 0 0", gy, " ")
    printf "%%TF.FileFunction,Legend,%s*%%\n", side
    print "%TF.FilePolarity,Positive*%"
    print "%FSLAX46Y46*%"
    print "%MOMM*%"
    print "%LPD*%"
    print "G01*"
    print "%ADD10C,0.150000*%"
    print "D10*"
    for (r = 0; r < a; r++)
      for (q = 0; q < b; q++) {
        x0 = q * 800000
        y0 = r * 1200000
        printf "X%dY%dD02*\n", x0 + gx[1] * 1000, y0 + gy[1] * 1000
        for (j = 2; j <= 6; j++)
          printf "X%dY%dD01*\n", x0 + gx[j] * 1000, y0 + gy[j] * 1000
      }
  }
  print "M02*"
}'
