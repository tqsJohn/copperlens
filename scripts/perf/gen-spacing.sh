#!/usr/bin/env bash
# PERF-004 / PERF-005 计时语料：单层 RS-274X 写到 stdout（坐标单位 nm），输出确定。
#
# - saw <n>：两块相对的锯齿 region，W = 2n·50 µm。A 从 (0, 0) 到 (W, 0)，再沿顶边从 x = W 到 0
#   依次经过 (k·50 µm, 1 mm + (k 为奇数 ? 0.1 mm : 0))，k = 2n..0，最后闭合；B 从 (0, 3 mm) 到
#   (W, 3 mm)，再依次经过 (k·50 µm, 1.25 mm + (k 为奇数 ? 0 : 0.1 mm))，最后闭合。齿尖间隙
#   0.15 mm，期望 min_spacing = 150000（图元对路径）。
# - sawc <n>：saw 之后 %LPC*% 在 (W + 50 mm, 0) flash 一次 D12，使线距走布尔路径。
# - pour <n>：n×n 个格子（格心 (2i+1, 2j+1) mm）；一个 Dark region 覆盖 0..2n mm 见方；%LPC*% 在
#   每个格心 flash D10，再 %LPD*% 在每个格心 flash D11。期望 min_spacing = 200000。
# - pourR <n>：pour 之后在 (2n + 5 mm, 0) 与 (2n + 5.5 mm, 0) 各 flash 一次 D11，期望 100000。
#
# 用法：bash scripts/perf/gen-spacing.sh <saw|sawc|pour|pourR> <n> > <kind>.gbr
set -euo pipefail

if [[ $# -ne 2 || ! "$1" =~ ^(saw|sawc|pour|pourR)$ || ! "$2" =~ ^[0-9]+$ || "$2" -lt 1 ]]; then
  echo "usage: $0 <saw|sawc|pour|pourR> <n>  (n >= 1)" >&2
  exit 2
fi

awk -v kind="$1" -v n="$2" 'BEGIN {
  print "%TF.FileFunction,Copper,L1,Top*%"
  print "%FSLAX46Y46*%"
  print "%MOMM*%"
  print "%ADD10C,0.8*%"
  print "%ADD11C,0.4*%"
  print "%ADD12C,0.1*%"
  print "G01*"
  if (kind == "saw" || kind == "sawc") {
    w = 2 * n * 50000
    print "G36*"
    print "X0Y0D02*"
    printf "X%dY0D01*\n", w
    for (k = 2 * n; k >= 0; k--)
      printf "X%dY%dD01*\n", k * 50000, 1000000 + (k % 2 == 1 ? 100000 : 0)
    print "X0Y0D01*"
    print "G37*"
    print "G36*"
    print "X0Y3000000D02*"
    printf "X%dY3000000D01*\n", w
    for (k = 2 * n; k >= 0; k--)
      printf "X%dY%dD01*\n", k * 50000, 1250000 + (k % 2 == 1 ? 0 : 100000)
    print "X0Y3000000D01*"
    print "G37*"
    if (kind == "sawc") {
      print "%LPC*%"
      print "D12*"
      printf "X%dY0D03*\n", w + 50000000
    }
  } else {
    side = 2 * n * 1000000
    print "G36*"
    print "X0Y0D02*"
    printf "X%dY0D01*\n", side
    printf "X%dY%dD01*\n", side, side
    printf "X0Y%dD01*\n", side
    print "X0Y0D01*"
    print "G37*"
    print "%LPC*%"
    print "D10*"
    for (j = 0; j < n; j++)
      for (i = 0; i < n; i++)
        printf "X%dY%dD03*\n", (2 * i + 1) * 1000000, (2 * j + 1) * 1000000
    print "%LPD*%"
    print "D11*"
    for (j = 0; j < n; j++)
      for (i = 0; i < n; i++)
        printf "X%dY%dD03*\n", (2 * i + 1) * 1000000, (2 * j + 1) * 1000000
    if (kind == "pourR") {
      printf "X%dY0D03*\n", side + 5000000
      printf "X%dY0D03*\n", side + 5500000
    }
  }
  print "M02*"
}'
