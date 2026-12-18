#!/usr/bin/env bash
# COR2-R1 / PERF2-002 语料：KiCad 风格 45° 弧形走线，单层 RS-274X 写到 stdout（坐标单位 nm），输出确定。
#
# n 条 C0.25 走线，第 k 条（k = 0..n-1）y0 = k·1 mm：
#   X0Y{y0}D02 → X10000000Y{y0}D01（水平直线）
#   → G03 X10707107Y{y0+292893}I0J1000000D01（45° 逆时针圆弧，圆心 (10 mm, y0 + 1 mm)，r = 1 mm）
#   → G01 X14242641Y{y0+3828427}D01（沿 45° 再走 5 mm）。
# 给出 pad 参数时在 (0, −5 mm) flash 一个 C1.0（期望单条走线的 min_spacing = 4375000）。
# 两条走线（节距 1 mm）的真值为 1e6·cos45° − 250000 ≈ 457107。
#
# 用法：bash scripts/perf/gen-arc-tracks.sh <n> [pad] > arc.gbr
set -euo pipefail

if [[ $# -lt 1 || $# -gt 2 || ! "$1" =~ ^[0-9]+$ || "$1" -lt 1 || ( $# -eq 2 && "$2" != "pad" ) ]]; then
  echo "usage: $0 <n> [pad]  (n >= 1)" >&2
  exit 2
fi

awk -v n="$1" -v pad="${2:-}" 'BEGIN {
  print "%TF.FileFunction,Copper,L1,Top*%"
  print "%FSLAX46Y46*%"
  print "%MOMM*%"
  print "%ADD10C,0.25*%"
  print "%ADD11C,1.0*%"
  print "G75*"
  print "G01*"
  print "D10*"
  for (k = 0; k < n; k++) {
    y0 = k * 1000000
    printf "X0Y%dD02*\n", y0
    printf "X10000000Y%dD01*\n", y0
    printf "G03*\nX10707107Y%dI0J1000000D01*\n", y0 + 292893
    printf "G01*\nX14242641Y%dD01*\n", y0 + 3828427
  }
  if (pad == "pad") {
    print "D11*"
    print "X0Y-5000000D03*"
  }
  print "M02*"
}'
