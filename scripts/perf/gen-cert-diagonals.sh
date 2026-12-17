#!/usr/bin/env bash
# PERF-006 计时语料：单层 RS-274X 写到 stdout。头部与 GAP-1 语料（c4-scale.gbr）相同；
# 100×100 个 C0.6 flash（1 mm 间距，0..99 mm），再加 N 条 C0.25 的 45° 走线：
# 第 k 条（k = 0..N−1）从 (0, y_k) 到 (99 mm − y_k, 99 mm)，y_k = ⌊k·99 mm / N⌋。输出确定。
#
# 用法：bash scripts/perf/gen-cert-diagonals.sh <N> > diag<N>.gbr
set -euo pipefail

if [[ $# -ne 1 || ! "$1" =~ ^[0-9]+$ || "$1" -lt 1 ]]; then
  echo "usage: $0 <N>  (N >= 1 diagonal traces)" >&2
  exit 2
fi

awk -v n="$1" 'BEGIN {
  print "%TF.FileFunction,Copper,L1,Top*%"
  print "%TF.FilePolarity,Positive*%"
  print "%FSLAX46Y46*%"
  print "%MOMM*%"
  print "%ADD10C,0.600000*%"
  print "%ADD11C,0.250000*%"
  print "G75*"
  print "G01*"
  print "D10*"
  for (j = 0; j < 100; j++)
    for (i = 0; i < 100; i++)
      printf "X%dY%dD03*\n", i * 1000000, j * 1000000
  print "D11*"
  for (k = 0; k < n; k++) {
    # k·99000000 < 2^53 可精确表示；正确舍入的除法不会越过整数边界，int() 即 floor
    y = int(k * 99000000 / n)
    printf "X0Y%dD02*\n", y
    printf "X%dY99000000D01*\n", 99000000 - y
  }
  print "M02*"
}'
