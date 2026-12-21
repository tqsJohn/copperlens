#!/usr/bin/env bash
# copperlens-corpus 外部语料按固定 commit 拉取：读 pin.tsv（唯一 pin 来源）的 url 与 40 位 commit，
# 经 https 浅取到 <dest>/<commit>/（默认 fixtures/external/.cache/_copperlens-corpus/，已在 .gitignore
# 中忽略，板文件永不入库）。缓存已在该 commit 且工作树干净时直接退出、不联网；缓存脏或 commit 不符时
# 删除重取。先取到同父目录下的临时目录，校验 HEAD 后再 mv 原子落位。拉取后运行
#   cargo test --release -p copperlens --features corpus-validation --test corpus_validation --locked -- --nocapture
#
# 用法：scripts/fixtures/fetch-corpus.sh [--pin <tsv>] [--dest <dir>]
# pin.tsv：表头 url<TAB>commit，恰好一行数据，2 个非空字段，只用 LF；url 只接受 https://，
# commit 为 40 位小写十六进制。风格与 fetch-external.sh 一致；任一步失败退出码非 0。
set -euo pipefail
export LC_ALL=C

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
pin="$repo_root/fixtures/external/copperlens-corpus/pin.tsv"
dest="$repo_root/fixtures/external/.cache/_copperlens-corpus"
tab=$'\t'
header="url${tab}commit"

die() {
  printf 'fetch-corpus: %s\n' "$*" >&2
  exit 1
}

usage() {
  echo "usage: $0 [--pin <tsv>] [--dest <dir>]" >&2
  exit "${1:-2}"
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --pin | --dest)
      [[ $# -ge 2 ]] || usage
      if [[ "$1" == --pin ]]; then pin=$2; else dest=$2; fi
      shift 2
      ;;
    -h | --help) usage 0 ;;
    *) usage ;;
  esac
done

# 全部 pin 校验在创建 dest 之前完成
[[ -f "$pin" ]] || die "$pin: not found"

url=""
commit=""
rows=0
lineno=0
while IFS= read -r line || [[ -n "$line" ]]; do
  lineno=$((lineno + 1))
  at="$pin:$lineno"
  [[ "$line" != *$'\r'* ]] || die "$at: carriage return found; use LF line endings"
  if [[ $lineno -eq 1 ]]; then
    [[ "$line" == "$header" ]] || die "$at: header must be url, commit separated by a tab"
    continue
  fi
  rows=$((rows + 1))
  [[ $rows -eq 1 ]] || die "$at: exactly one pin row is allowed"
  tabs=${line//[!$tab]/}
  [[ ${#tabs} -eq 1 ]] || die "$at: expected 2 tab-separated fields"
  url=${line%%"$tab"*}
  commit=${line#*"$tab"}
  [[ -n "$url" && -n "$commit" ]] || die "$at: empty field"
  case "$url" in
    https://*) ;;
    *) die "$at: only https:// URLs are allowed, got \"$url\"" ;;
  esac
  [[ "$commit" =~ ^[0-9a-f]{40}$ ]] || die "$at: commit must be 40 lowercase hex digits"
done <"$pin"
[[ $lineno -ge 1 ]] || die "$pin: empty file; the header line is required"
[[ $rows -eq 1 ]] || die "$pin: no pin row"

command -v git >/dev/null 2>&1 || die "git is required"

target="$dest/$commit"

# 必须先判 .git 目录存在，否则 git -C 会向上找到 copperlens 仓本身
is_clean() { # <dir>
  [[ -d "$1/.git" ]] &&
    [[ "$(git -C "$1" rev-parse --verify -q HEAD)" == "$commit" ]] &&
    [[ -z "$(git -C "$1" status --porcelain --untracked-files=all)" ]]
}

if [[ -e "$target" ]]; then
  if is_clean "$target"; then
    echo "fetch-corpus: cache hit $commit"
    exit 0
  fi
  printf 'fetch-corpus: %s is dirty or not at %s; refetching\n' "$target" "$commit" >&2
  rm -rf -- "$target"
fi

tmp=""
cleanup() {
  if [[ -n "$tmp" ]]; then rm -rf -- "$tmp"; fi
}
trap cleanup EXIT

mkdir -p -- "$dest"
tmp="$(mktemp -d "$dest/.fetch.XXXXXX")"
git -c init.defaultBranch=main -C "$tmp" init -q
fetched=0
for i in 1 2 3; do
  if GIT_TERMINAL_PROMPT=0 git -C "$tmp" fetch -q --depth 1 --no-tags "$url" "$commit"; then
    fetched=1
    break
  fi
  printf 'fetch-corpus: fetch attempt %s/3 failed\n' "$i" >&2
  if [[ $i -lt 3 ]]; then sleep $((i * 2)); fi
done
[[ $fetched -eq 1 ]] || die "could not fetch $commit from $url after 3 attempts; check network access"
git -C "$tmp" -c advice.detachedHead=false checkout -q --detach FETCH_HEAD
head="$(git -C "$tmp" rev-parse HEAD)"
[[ "$head" == "$commit" ]] || die "fetched HEAD $head does not match pin $commit"
[[ -z "$(git -C "$tmp" status --porcelain --untracked-files=all)" ]] ||
  die "fetched checkout of $commit is not clean"
mv -- "$tmp" "$target"
tmp=""
echo "fetch-corpus: $commit ready in $target"
