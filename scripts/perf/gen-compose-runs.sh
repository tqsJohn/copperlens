#!/usr/bin/env bash
# PERF-003 计时语料：向 stdout 输出单层 RS-274X 铜层。
#
#   bash scripts/perf/gen-compose-runs.sh <n> <alt|grp>
#
# n×n 个格子，间距 5 mm；每格有 1 个 4.5 mm 见方的 Dark region（格子原点起）、4 个 D10 Clear
# flash 与 4 个 D11 Dark flash，位置为格子原点 + (1.125|3.375 mm, 1.125|3.375 mm)。
# alt：按格子依次输出 LPD region → LPC D10×4 → LPD D11×4（极性交替，R 随 n² 增长）；
# grp：先输出全部 region，再输出全部 Clear，最后输出全部 Dark flash（R = 3）。
# 两种顺序的铜面积相同。输出确定（不含时间戳）。
set -euo pipefail

if [ "$#" -ne 2 ] || ! [[ "$1" =~ ^[1-9][0-9]*$ ]] || { [ "$2" != alt ] && [ "$2" != grp ]; }; then
  echo "usage: $0 <n> <alt|grp>" >&2
  exit 2
fi
n="$1"
mode="$2"

awk -v n="$n" -v mode="$mode" '
# 坐标格式 4.6、单位 mm：整数值 = mm × 10^6
function xy(x, y) { return sprintf("X%dY%d", x, y) }
function region(ox, oy) {
  print "G36*"
  print xy(ox, oy) "D02*"
  print xy(ox + side, oy) "D01*"
  print xy(ox + side, oy + side) "D01*"
  print xy(ox, oy + side) "D01*"
  print xy(ox, oy) "D01*"
  print "G37*"
}
function flashes(ox, oy, d) {
  print "D" d "*"
  print xy(ox + a, oy + a) "D03*"
  print xy(ox + b, oy + a) "D03*"
  print xy(ox + a, oy + b) "D03*"
  print xy(ox + b, oy + b) "D03*"
}
BEGIN {
  pitch = 5000000; side = 4500000; a = 1125000; b = 3375000
  print "%TF.FileFunction,Copper,L1,Top*%"
  print "%FSLAX46Y46*%"
  print "%MOMM*%"
  print "%ADD10C,0.8*%"
  print "%ADD11C,0.4*%"
  print "G01*"
  if (mode == "alt") {
    for (j = 0; j < n; j++) for (i = 0; i < n; i++) {
      ox = i * pitch; oy = j * pitch
      print "%LPD*%"; region(ox, oy)
      print "%LPC*%"; flashes(ox, oy, 10)
      print "%LPD*%"; flashes(ox, oy, 11)
    }
  } else {
    print "%LPD*%"
    for (j = 0; j < n; j++) for (i = 0; i < n; i++) region(i * pitch, j * pitch)
    print "%LPC*%"
    for (j = 0; j < n; j++) for (i = 0; i < n; i++) flashes(i * pitch, j * pitch, 10)
    print "%LPD*%"
    for (j = 0; j < n; j++) for (i = 0; i < n; i++) flashes(i * pitch, j * pitch, 11)
  }
  print "M02*"
}
'
