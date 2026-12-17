#!/usr/bin/env bash
# copyleft / 未声明许可的外部语料 opt-in 下载（D8，PITFALLS L1）：按 sources.tsv 逐条下载到 --dest
# （默认 fixtures/external/.cache/，已在 .gitignore 中忽略，永不入库），校验 SHA-256，再把该条目的
# license_url 下载为 <name>.LICENSE。默认 CI 不运行；下载后运行
#   cargo test -p copperlens --features external-corpus --test external_corpus --locked
#
# 用法：scripts/fixtures/fetch-external.sh [--sources <tsv>] [--dest <dir>]
# sources.tsv：表头 name<TAB>url<TAB>sha256<TAB>spdx<TAB>license_url，每行 5 个非空字段，只用 LF；
# name 只含 [A-Za-z0-9._-]、以字母或数字开头、不以 .LICENSE / .part 结尾；url 与 license_url 只接受
# https:// 或 file://（重定向只允许 https）。先校验全部行再下载；任一步失败退出码非 0，
# sha256 不符的下载会被删除。
set -euo pipefail
export LC_ALL=C

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
sources="$repo_root/fixtures/external/sources.tsv"
dest="$repo_root/fixtures/external/.cache"
tab=$'\t'
header="name${tab}url${tab}sha256${tab}spdx${tab}license_url"

die() {
  printf 'fetch-external: %s\n' "$*" >&2
  exit 1
}

usage() {
  echo "usage: $0 [--sources <tsv>] [--dest <dir>]" >&2
  exit "${1:-2}"
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --sources | --dest)
      [[ $# -ge 2 ]] || usage
      if [[ "$1" == --sources ]]; then sources=$2; else dest=$2; fi
      shift 2
      ;;
    -h | --help) usage 0 ;;
    *) usage ;;
  esac
done

[[ -f "$sources" ]] || die "$sources: not found"

names=()
urls=()
sums=()
license_urls=()
seen="|"
lineno=0
while IFS= read -r line || [[ -n "$line" ]]; do
  lineno=$((lineno + 1))
  at="$sources:$lineno"
  [[ "$line" != *$'\r'* ]] || die "$at: carriage return found; use LF line endings"
  if [[ $lineno -eq 1 ]]; then
    [[ "$line" == "$header" ]] || die "$at: header must be name, url, sha256, spdx, license_url separated by tabs"
    continue
  fi
  tabs=${line//[!$tab]/}
  [[ ${#tabs} -eq 4 ]] || die "$at: expected 5 tab-separated fields"
  rest=$line
  name=${rest%%"$tab"*}
  rest=${rest#*"$tab"}
  url=${rest%%"$tab"*}
  rest=${rest#*"$tab"}
  sha=${rest%%"$tab"*}
  rest=${rest#*"$tab"}
  spdx=${rest%%"$tab"*}
  license_url=${rest#*"$tab"}
  for field in "$name" "$url" "$sha" "$spdx" "$license_url"; do
    [[ -n "$field" ]] || die "$at: empty field"
  done
  [[ "$name" =~ ^[A-Za-z0-9][A-Za-z0-9._-]*$ ]] || die "$at: name \"$name\" must match [A-Za-z0-9][A-Za-z0-9._-]*"
  case "$name" in
    *.LICENSE | *.part) die "$at: name \"$name\" must not end with .LICENSE or .part" ;;
  esac
  case "$seen" in
    *"|$name|"*) die "$at: duplicate name \"$name\"" ;;
  esac
  seen="$seen$name|"
  [[ "$sha" =~ ^[0-9a-f]{64}$ ]] || die "$at: sha256 must be 64 lowercase hex digits"
  for u in "$url" "$license_url"; do
    case "$u" in
      https://* | file://*) ;;
      *) die "$at: only https:// and file:// URLs are allowed, got \"$u\"" ;;
    esac
  done
  names+=("$name")
  urls+=("$url")
  sums+=("$sha")
  license_urls+=("$license_url")
done <"$sources"
[[ $lineno -ge 1 ]] || die "$sources: empty file; the header line is required"

if [[ ${#names[@]} -eq 0 ]]; then
  echo "fetch-external: $sources registers no external sources; nothing to download"
  exit 0
fi

if command -v sha256sum >/dev/null 2>&1; then
  sha_check=(sha256sum -c -)
elif command -v shasum >/dev/null 2>&1; then
  sha_check=(shasum -a 256 -c -)
else
  die "sha256sum or shasum is required"
fi

fetch() { # <url> <output>
  curl -fsSL --proto '=https,file' --proto-redir '=https' -o "$2" "$1"
}

part=""
cleanup() {
  if [[ -n "$part" ]]; then rm -f -- "$part"; fi
}
trap cleanup EXIT

mkdir -p -- "$dest"
for i in "${!names[@]}"; do
  name=${names[i]}
  part="$dest/$name.part"
  echo "fetch-external: $name <- ${urls[i]}"
  fetch "${urls[i]}" "$part"
  printf '%s  %s\n' "${sums[i]}" "$part" | "${sha_check[@]}" ||
    die "$name: sha256 does not match ${sums[i]}; the download was discarded"
  mv -f -- "$part" "$dest/$name"
  fetch "${license_urls[i]}" "$dest/$name.LICENSE"
done
echo "fetch-external: ${#names[@]} source(s) ready in $dest"
