#!/usr/bin/env bash
# measure 工作量计量（TASK-007）的对抗与诊断语料，单一来源：单层 RS-274X 写到 stdout，坐标为整数
# （4.6 格式，坐标即 nm），输出确定。
#
#   circles <side>               side × side 个 C50 圆，SR 步长 0.01 mm（两两重叠；SEC2-R1）
#   grid <n>                     C0.05：n 条水平线（SR Y 步长 0.1 mm）+ n 条竖直线（SR X 步长 0.1 mm），
#                                各长 n · 0.1 mm，n² 个交点
#   stripes <n> [<k>]            n 条竖直 C0.05 × 100 mm 走线，SR X 步长 0.1 mm（SEC2-007）
#   hstripes <n> [<k>]           n 条水平 C0.05 × 100 mm 走线，SR Y 步长 0.1 mm（扫描分段）
#   zig <segs> <pads> [<k>]      锯齿走线：⌈√pads⌉ 列 C0.6 焊盘（节距 1 mm，从 y = −5 mm 向下），再接 C0.2
#                                走线，每行 200 段，奇数段 +1 mm、偶数段 +0.2 mm 并在 y 与 y + 0.2 mm 间切换，
#                                行距 0.6 mm（与 run-review-gaps-2 的 z24k / z28k 同形）
#
# k 为铜层序号（默认 1）：1 → Top，3 → Bot，其他 → Inr。
#
# 用法：bash scripts/perf/gen-measure-cost.sh <kind> <args...> > out.gbr
set -euo pipefail

usage() {
  echo "usage: $0 circles <side> | grid <n> | stripes <n> [<k>] | hstripes <n> [<k>] | zig <segs> <pads> [<k>]" >&2
  exit 2
}

[[ $# -ge 2 ]] || usage
kind=$1
shift
for a in "$@"; do
  [[ "$a" =~ ^[0-9]+$ ]] || usage
done

case "$kind" in
  circles | grid)
    [[ $# -eq 1 && "$1" -ge 1 ]] || usage
    n=$1 m=0 k=1
    ;;
  stripes | hstripes)
    [[ ($# -eq 1 || $# -eq 2) && "$1" -ge 1 ]] || usage
    n=$1 m=0 k=${2:-1}
    ;;
  zig)
    [[ ($# -eq 2 || $# -eq 3) && "$1" -ge 1 ]] || usage
    n=$1 m=$2 k=${3:-1}
    ;;
  *) usage ;;
esac
[[ "$k" -ge 1 ]] || usage

awk -v kind="$kind" -v n="$n" -v m="$m" -v k="$k" 'BEGIN {
  side = (k == 1) ? "Top" : (k == 3) ? "Bot" : "Inr"
  printf "%%TF.FileFunction,Copper,L%d,%s*%%\n", k, side
  print "%FSLAX46Y46*%"
  print "%MOMM*%"
  print "%LPD*%"
  print "G01*"
  if (kind == "circles") {
    print "%ADD10C,50*%"
    print "D10*"
    printf "%%SRX%dY%dI0.01J0.01*%%\n", n, n
    print "X0Y0D03*"
    print "%SR*%"
  } else if (kind == "grid") {
    print "%ADD10C,0.05*%"
    print "D10*"
    printf "%%SRX1Y%dI0J0.1*%%\n", n
    print "X0Y0D02*"
    printf "X%dY0D01*\n", n * 100000
    print "%SR*%"
    printf "%%SRX%dY1I0.1J0*%%\n", n
    print "X0Y0D02*"
    printf "X0Y%dD01*\n", n * 100000
    print "%SR*%"
  } else if (kind == "stripes") {
    print "%ADD10C,0.05*%"
    print "D10*"
    printf "%%SRX%dY1I0.1J0*%%\n", n
    print "X0Y0D02*"
    print "X0Y100000000D01*"
    print "%SR*%"
  } else if (kind == "hstripes") {
    print "%ADD10C,0.05*%"
    print "D10*"
    printf "%%SRX1Y%dI0J0.1*%%\n", n
    print "X0Y0D02*"
    print "X100000000Y0D01*"
    print "%SR*%"
  } else {
    print "%ADD10C,0.6*%"
    print "%ADD11C,0.2*%"
    print "D10*"
    cols = 0
    while (cols * cols < m) cols++
    for (p = 0; p < m; p++)
      printf "X%dY%dD03*\n", (p % cols) * 1000000, -5000000 - int(p / cols) * 1000000
    print "D11*"
    for (s = 0; s < n; s++) {
      if (s % 200 == 0) {
        y = int(s / 200) * 600000
        x = 0
        up = 0
        printf "X0Y%dD02*\n", y
      }
      if (s % 2 == 0) {
        x += 1000000
      } else {
        x += 200000
        up = 1 - up
      }
      printf "X%dY%dD01*\n", x, y + (up ? 200000 : 0)
    }
  }
  print "M02*"
}'
