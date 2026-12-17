#!/usr/bin/env bash
# 冻结 kicad-cli 导出（D8，PITFALLS L5）：用固定版本的 kicad-cli 从为本仓库编写的 MIT 设计导出 Gerber、
# job 与 Excellon 钻孔文件，把生成时间统一替换为 2000-01-01T00:00:00+00:00，写入 set 目录并生成
# MANIFEST.tsv（origin = kicad-frozen、license = MIT、generator = "kicad-cli <版本>"）。禁止导出客户文件。
#
# 用法：
#   scripts/fixtures/freeze-kicad-export.sh <board.kicad_pcb> <out_dir>
#   scripts/fixtures/freeze-kicad-export.sh --self-test
# out_dir 通常为 fixtures/kicad-frozen/<set>/，必须不存在或为空。kicad-cli 不在 PATH 中时，用环境变量
# KICAD_CLI 指定其路径。--self-test 只用脚本内嵌的样本检查归一化、残留检查、MANIFEST 生成与完整流程
# （以 kicad-cli 替身运行），不需要安装 kicad-cli。
set -euo pipefail
export LC_ALL=C

# 升级 KiCad 时：按新版本的 --help 核对下面的参数，再重新冻结全部 kicad-frozen set
readonly KICAD_CLI_VERSION="9.0.9"
readonly FROZEN_DATE="2000-01-01T00:00:00+00:00"
readonly FIXTURE_LICENSE="MIT"
readonly MANIFEST_HEADER=$'path\torigin\tlicense\tsha256\tgenerator\tnotes'
readonly MANIFEST_NOTES="kicad-cli pcb export gerbers/drill; dates frozen"
# 参数已按 KiCad 9.0.9 的 kicad-cli 文档核对；每次执行时还会按 kicad-cli 的 --help 核对一遍
GERBER_ARGS=(--layers "F.Cu,B.Cu,F.Paste,B.Paste,F.Silkscreen,B.Silkscreen,F.Mask,B.Mask,Edge.Cuts"
  --precision 6 --no-protel-ext)
DRILL_ARGS=(--format excellon --drill-origin absolute --excellon-zeros-format decimal
  --excellon-oval-format alternate --excellon-units mm --excellon-separate-th)
# ISO 8601 时间戳：日期与时间之间为 T 或空格，可带小数秒与时区（Z、±hh、±hhmm、±hh:mm）
readonly STAMP_RE='[0-9]{4}-[0-9]{2}-[0-9]{2}[T ][0-9]{2}:[0-9]{2}:[0-9]{2}([.][0-9]+)?(Z|[+-][0-9]{2}(:?[0-9]{2})?)?'
readonly FROZEN_RE='2000-01-01T00:00:00[+]00:00'

die() {
  printf 'freeze-kicad-export: %s\n' "$*" >&2
  exit 1
}

usage() {
  echo "usage: $0 <board.kicad_pcb> <out_dir> | --self-test" >&2
  exit "${1:-2}"
}

# 把 TF.CreationDate（%TF / G04 #@! TF / Excellon ; #@! TF 三种写法）、gbrjob 的 "CreationDate"，以及
# G04 / ; DRILL 头注释中 " date <时间戳>" 的值替换为 FROZEN_DATE；其余字节不变（含 CR）
normalize_dates() { # <in> <out>
  sed -E \
    -e "s/(TF[.]CreationDate,)${STAMP_RE}/\\1${FROZEN_DATE}/g" \
    -e "s/(\"CreationDate\"[[:space:]]*:[[:space:]]*\")[^\"]*\"/\\1${FROZEN_DATE}\"/g" \
    -e "s/( date )${STAMP_RE}/\\1${FROZEN_DATE}/g" \
    "$1" >"$2"
}

# 打印仍含 CreationDate 或非冻结时间戳的行（带行号）；没有残留时不输出
leftover_stamps() { # <file>
  local stripped
  stripped="$(sed -E -e "s/CreationDate\"?[[:space:]]*[:,][[:space:]]*\"?${FROZEN_RE}//g" \
    -e "s/${FROZEN_RE}//g" "$1")"
  grep -nE "CreationDate|${STAMP_RE}" <<<"$stripped" || [[ $? -eq 1 ]]
}

# 打印 help 文本中没有出现的 -- 选项（每行一个）
missing_flags() { # <help text> <args...>
  local help=$1 arg
  shift
  for arg in "$@"; do
    case "$arg" in
      --*) grep -qE -- "(^|[^[:alnum:]-])${arg}([^[:alnum:]-]|\$)" <<<"$help" || printf '%s\n' "$arg" ;;
    esac
  done
}

# 按 kicad-cli 的 --help 核对导出参数
require_flags() { # <cli> <export subcommand> <args...>
  local cli=$1 sub=$2 help missing
  shift 2
  help="$("$cli" pcb export "$sub" --help 2>&1)" || die "kicad-cli pcb export $sub --help failed"
  missing="$(missing_flags "$help" "$@")"
  [[ -z "$missing" ]] || die "kicad-cli pcb export $sub --help does not list: ${missing//$'\n'/ }"
}

sha256_of() { # <file>
  local line
  if command -v sha256sum >/dev/null 2>&1; then
    line="$(sha256sum <"$1")"
  else
    line="$(shasum -a 256 <"$1")"
  fi
  printf '%s\n' "${line%% *}"
}

# 为 dir 下的全部文件（C locale 排序）写 MANIFEST.tsv
write_manifest() { # <dir> <manifest> <notes>
  local path sha
  {
    printf '%s\n' "$MANIFEST_HEADER"
    for path in "$1"/*; do
      sha="$(sha256_of "$path")"
      printf '%s\tkicad-frozen\t%s\t%s\tkicad-cli %s\t%s\n' \
        "${path##*/}" "$FIXTURE_LICENSE" "$sha" "$KICAD_CLI_VERSION" "$3"
    done
  } >"$2"
}

freeze() { # <board.kicad_pcb> <out_dir>
  local board=$1 out=$2 cli=${KICAD_CLI:-kicad-cli} stage=$tmp_root/export version f hits
  [[ -f "$board" ]] || die "$board: board file not found"
  if [[ -e "$out" ]]; then
    [[ -d "$out" && -z "$(ls -A -- "$out")" ]] || die "$out: must not exist or be empty"
  fi
  command -v -- "$cli" >/dev/null 2>&1 ||
    die "kicad-cli not found; install KiCad $KICAD_CLI_VERSION or set KICAD_CLI to its path"
  version="$("$cli" version --format plain)" || die "kicad-cli version failed"
  version=${version%$'\r'}
  [[ "$version" == "$KICAD_CLI_VERSION" ]] ||
    die "kicad-cli reports version \"$version\"; this script is frozen to $KICAD_CLI_VERSION"
  require_flags "$cli" gerbers "${GERBER_ARGS[@]}"
  require_flags "$cli" drill "${DRILL_ARGS[@]}"

  mkdir -- "$stage"
  "$cli" pcb export gerbers "${GERBER_ARGS[@]}" --output "$stage/" "$board"
  "$cli" pcb export drill "${DRILL_ARGS[@]}" --output "$stage/" "$board"
  [[ -n "$(ls -A -- "$stage")" ]] || die "kicad-cli wrote no files"
  for f in "$stage"/*; do
    [[ -f "$f" && ! -L "$f" ]] || die "kicad-cli wrote an unexpected entry: ${f##*/}"
    normalize_dates "$f" "$f.frozen"
    mv -f -- "$f.frozen" "$f"
    hits="$(leftover_stamps "$f")"
    [[ -z "$hits" ]] || die "${f##*/}: timestamps remain after normalization (extend normalize_dates):"$'\n'"$hits"
  done

  mkdir -p -- "$out"
  cp -- "$stage"/* "$out"/
  write_manifest "$stage" "$out/MANIFEST.tsv" "$MANIFEST_NOTES"
  echo "froze $(ls -- "$stage" | wc -l | tr -d ' ') file(s) into $out with kicad-cli $KICAD_CLI_VERSION"
  echo "next: COPPERLENS_FIXTURE_SETS=kicad-frozen/$(basename -- "$out") cargo test -p copperlens --test fixture_policy --locked"
}

# ---- 自检

# 自检样本（合成数据，模仿 KiCad 9 的输出）；$1 = raw（导出原样）| frozen（期望的归一化结果）
sample_gerber_x2() {
  local created="2026-12-16T10:20:30+08:00" header="2026-12-16 10:20:30"
  if [[ $1 == frozen ]]; then created=$FROZEN_DATE header=$FROZEN_DATE; fi
  cat <<EOF
%TF.GenerationSoftware,KiCad,Pcbnew,9.0.9*%
%TF.CreationDate,${created}*%
%TF.FileFunction,Copper,L1,Top*%
%FSLAX46Y46*%
G04 Created by KiCad (PCBNEW 9.0.9) date ${header}*
%MOMM*%
%ADD10C,0.200000*%
D10*
X100000000Y-80000000D03*
M02*
EOF
}

sample_gerber_x1() {
  local created="2026-12-16T10:20:30-05:30" header="2026-12-16 10:20:30"
  if [[ $1 == frozen ]]; then created=$FROZEN_DATE header=$FROZEN_DATE; fi
  cat <<EOF
G04 #@! TF.CreationDate,${created}*
%FSLAX46Y46*%
G04 Created by KiCad (PCBNEW 9.0.9) date ${header}*
M02*
EOF
}

sample_drill() {
  local created="2026-12-16T10:20:30+08:00" header="2026-12-16T10:20:30+0800"
  if [[ $1 == frozen ]]; then created=$FROZEN_DATE header=$FROZEN_DATE; fi
  cat <<EOF
M48
; DRILL file {KiCad 9.0.9} date ${header}
; #@! TF.CreationDate,${created}
; #@! TF.FileFunction,Plated,1,2,PTH
METRIC
T1C0.400
%
T1
X110.0Y-90.0
M30
EOF
}

sample_job() {
  local created="2026-12-16T10:20:30Z"
  if [[ $1 == frozen ]]; then created=$FROZEN_DATE; fi
  cat <<EOF
{
  "Header": {
    "GenerationSoftware": {"Vendor": "KiCad", "Application": "Pcbnew", "Version": "9.0.9"},
    "CreationDate":  "${created}"
  },
  "GeneralSpecs": {"LayerNumber": 2}
}
EOF
}

to_crlf() {
  local line
  while IFS= read -r line; do printf '%s\r\n' "$line"; done
}

# 比较期望与实际输出，不同则打印 diff 后失败
expect_same() { # <expected> <actual> <label>
  cmp -s -- "$1" "$2" && return 0
  echo "freeze-kicad-export: self-test: $3 differs from the expected output:" >&2
  diff -u -- "$1" "$2" >&2 || [[ $? -eq 1 ]]
  exit 1
}

# kicad-cli 替身：版本取 STUB_KICAD_VERSION；导出时把 STUB_EXPORTS/<gerbers|drill>/ 下的文件复制到 --output
write_stub_cli() { # <path>
  cat >"$1" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ "$*" == "version --format plain" ]]; then
  echo "$STUB_KICAD_VERSION"
  exit 0
fi
[[ $# -ge 3 && "$1 $2" == "pcb export" ]] || exit 64
sub=$3
shift 3
if [[ "$*" == --help ]]; then
  case "$sub" in
    gerbers) echo "Usage: kicad-cli pcb export gerbers [--output OUTPUT_DIR] [--layers LAYER_LIST] [--precision PRECISION] [--no-protel-ext] INPUT_FILE" ;;
    drill) echo "Usage: kicad-cli pcb export drill [--output OUTPUT_DIR] [--format FORMAT] [--drill-origin DRILL_ORIGIN] [--excellon-zeros-format ZEROS_FORMAT] [--excellon-oval-format OVAL_FORMAT] [--excellon-units UNITS] [--excellon-separate-th] INPUT_FILE" ;;
    *) exit 64 ;;
  esac
  exit 0
fi
out=""
while [[ $# -gt 1 ]]; do
  if [[ $1 == --output ]]; then out=$2; fi
  shift
done
[[ -n "$out" && -f "$1" ]] || exit 64
cp -- "$STUB_EXPORTS/$sub"/* "$out"
EOF
  chmod +x "$1"
}

# 以 kicad-cli 替身运行本脚本的冻结流程（替身导出 <dir>/raw/ 下的样本），输出合并 stdout 与 stderr
freeze_with_stub() { # <self-test dir> <stub version> <out_dir>
  env KICAD_CLI="$1/kicad-cli" STUB_KICAD_VERSION="$2" STUB_EXPORTS="$1/raw" \
    bash "${BASH_SOURCE[0]}" "$1/board.kicad_pcb" "$3" 2>&1
}

self_test() {
  local dir=$tmp_root/self-test out=$tmp_root/self-test/kicad-frozen/board name kind help log
  mkdir -- "$dir"

  # 1. 归一化：只替换时间戳位置（含 CRLF 行尾），幂等；残留检查能发现原样本中的时间戳
  for name in gerber_x2 gerber_x1 drill job; do
    "sample_$name" raw >"$dir/$name.raw"
    "sample_$name" frozen >"$dir/$name.expected"
  done
  to_crlf <"$dir/drill.raw" >"$dir/drill_crlf.raw"
  to_crlf <"$dir/drill.expected" >"$dir/drill_crlf.expected"
  for name in gerber_x2 gerber_x1 drill drill_crlf job; do
    normalize_dates "$dir/$name.raw" "$dir/$name.out"
    expect_same "$dir/$name.expected" "$dir/$name.out" "normalized $name"
    normalize_dates "$dir/$name.out" "$dir/$name.again"
    expect_same "$dir/$name.out" "$dir/$name.again" "re-normalized $name"
    [[ -z "$(leftover_stamps "$dir/$name.out")" ]] || die "self-test: leftover check flags normalized $name"
    [[ -n "$(leftover_stamps "$dir/$name.raw")" ]] || die "self-test: leftover check misses the timestamps in $name"
  done

  # 2. MANIFEST：C locale 排序（B_Cu.gbr 在 a.drl 之前），sha256 为空串与 "abc" 的已知值
  mkdir -- "$dir/set"
  printf 'abc' >"$dir/set/B_Cu.gbr"
  : >"$dir/set/a.drl"
  write_manifest "$dir/set" "$dir/set.manifest" "self-test"
  {
    printf '%s\n' "$MANIFEST_HEADER"
    printf 'B_Cu.gbr\tkicad-frozen\tMIT\t%s\tkicad-cli %s\tself-test\n' \
      ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad "$KICAD_CLI_VERSION"
    printf 'a.drl\tkicad-frozen\tMIT\t%s\tkicad-cli %s\tself-test\n' \
      e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855 "$KICAD_CLI_VERSION"
  } >"$dir/set.expected"
  expect_same "$dir/set.expected" "$dir/set.manifest" "MANIFEST.tsv"

  # 3. 选项核对按完整选项名匹配
  help="Usage: kicad-cli pcb export drill [--format FORMAT] [--excellon-units UNITS] [--common-layers LIST]"
  [[ -z "$(missing_flags "$help" --format mm --excellon-units)" ]] || die "self-test: missing_flags rejects listed flags"
  [[ "$(missing_flags "$help" --excellon --layers --format)" == $'--excellon\n--layers' ]] ||
    die "self-test: missing_flags accepts partial flag names"

  # 4. 完整流程（kicad-cli 替身）：导出物逐字节等于期望的归一化结果，MANIFEST 覆盖全部文件；
  #    out_dir 非空、版本不符时失败
  printf '(kicad_pcb (version 20241229) (generator "pcbnew"))\n' >"$dir/board.kicad_pcb"
  write_stub_cli "$dir/kicad-cli"
  for kind in raw frozen; do
    mkdir -p -- "$dir/$kind/gerbers" "$dir/$kind/drill"
    sample_gerber_x2 "$kind" >"$dir/$kind/gerbers/board-F_Cu.gbr"
    sample_job "$kind" >"$dir/$kind/gerbers/board-job.gbrjob"
    sample_drill "$kind" >"$dir/$kind/drill/board-PTH.drl"
    sample_drill "$kind" | to_crlf >"$dir/$kind/drill/board-NPTH.drl"
  done
  mkdir -- "$dir/expected"
  cp -- "$dir/frozen/gerbers"/* "$dir/frozen/drill"/* "$dir/expected"/
  write_manifest "$dir/expected" "$dir/expected.manifest" "$MANIFEST_NOTES"

  log="$(freeze_with_stub "$dir" "$KICAD_CLI_VERSION" "$out")" ||
    die "self-test: freeze with the kicad-cli stub failed:"$'\n'"$log"
  [[ "$(ls -- "$out" | tr '\n' ' ')" == "MANIFEST.tsv $(ls -- "$dir/expected" | tr '\n' ' ')" ]] ||
    die "self-test: unexpected files in $out: $(ls -- "$out" | tr '\n' ' ')"
  for name in "$dir/expected"/*; do
    expect_same "$name" "$out/${name##*/}" "frozen ${name##*/}"
  done
  expect_same "$dir/expected.manifest" "$out/MANIFEST.tsv" "frozen MANIFEST.tsv"

  if log="$(freeze_with_stub "$dir" "$KICAD_CLI_VERSION" "$out")"; then
    die "self-test: freeze accepted a non-empty out_dir"
  fi
  [[ "$log" == *"must not exist or be empty"* ]] || die "self-test: unexpected error for a non-empty out_dir:"$'\n'"$log"
  if log="$(freeze_with_stub "$dir" 9.0.8 "$dir/other")"; then
    die "self-test: freeze accepted kicad-cli 9.0.8"
  fi
  [[ "$log" == *"frozen to $KICAD_CLI_VERSION"* ]] || die "self-test: unexpected error for a version mismatch:"$'\n'"$log"
  [[ ! -e "$dir/other" ]] || die "self-test: a failed freeze created its out_dir"

  echo "freeze-kicad-export: self-test passed (kicad-cli $KICAD_CLI_VERSION, frozen date $FROZEN_DATE)"
}

tmp_root=""
cleanup() {
  if [[ -n "$tmp_root" ]]; then rm -rf -- "$tmp_root"; fi
}
trap cleanup EXIT
tmp_root="$(mktemp -d)"

case "${1:-}" in
  --self-test)
    [[ $# -eq 1 ]] || usage
    self_test
    ;;
  -h | --help) usage 0 ;;
  *)
    [[ $# -eq 2 ]] || usage
    freeze "$1" "$2"
    ;;
esac
