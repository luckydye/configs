#!/bin/bash
set -euo pipefail

version=0.9.13

case "$(uname -s)-$(uname -m)" in
Darwin-arm64) platform=darwin-arm64 ;;
Darwin-x86_64) platform=darwin-x64 ;;
Linux-aarch64) platform=linux-arm64 ;;
Linux-x86_64) platform=linux-x64 ;;
*)
	echo "fp: unsupported platform $(uname -s)-$(uname -m)" >&2
	exit 1
	;;
esac

lib="$HOME/.cache/fp/opentui-native-v$version-$platform"
if [ ! -f "$lib/opentui.h" ]; then
	tmp=$(mktemp -d)
	trap 'rm -rf "$tmp"' EXIT
	url="https://github.com/anomalyco/opentui/releases/download/v$version/opentui-native-v$version-$platform.zip"
	curl -fsSL "$url" -o "$tmp/native.zip"
	mkdir -p "$lib"
	unzip -q "$tmp/native.zip" -d "$lib"
fi

cd "$(dirname "$0")"
OPENTUI_LIB_DIR="$lib" cargo build --release
