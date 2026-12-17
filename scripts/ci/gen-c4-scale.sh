#!/usr/bin/env bash
# GAP-1 语料：单层 10000 个 C0.6 flash（100 × 100，间距 1 mm）+ 134 条 C0.25 走线（100 条横线、34 条竖线），
# 约 1.3M 输入边。按字节重建会话语料 c4-scale.gbr（10279 行，sha256 af1b2928…0380314），输出到 stdout。
set -euo pipefail

printf '%s\n' \
  '%TF.FileFunction,Copper,L1,Top*%' \
  '%TF.FilePolarity,Positive*%' \
  '%FSLAX46Y46*%' \
  '%MOMM*%' \
  '%ADD10C,0.600000*%' \
  '%ADD11C,0.250000*%' \
  'G75*' \
  'G01*' \
  'D10*'
for j in $(seq 0 99); do
  for i in $(seq 0 99); do
    printf 'X%dY%dD03*\n' "$((i * 1000000))" "$((j * 1000000))"
  done
done
printf 'D11*\n'
for j in $(seq 0 99); do
  printf 'X0Y%dD02*\n' "$((j * 1000000))"
  printf 'X99000000Y%dD01*\n' "$((j * 1000000))"
done
for i in $(seq 0 3 99); do
  printf 'X%dY0D02*\n' "$((i * 1000000))"
  printf 'X%dY99000000D01*\n' "$((i * 1000000))"
done
printf 'M02*\n'
