#!/bin/sh
# Builds termote-gpui.exe (Windows x64) from Linux or WSL, with nothing
# installed on Windows:
#   - Rust's x86_64-pc-windows-gnullvm target, linked by llvm-mingw
#     (https://github.com/mstorsjo/llvm-mingw, unpacked anywhere: LLVM_MINGW);
#   - GPUI's Direct3D shaders compiled by Windows' own d3dcompiler_47.dll
#     through powershell.exe (WSL), or taken from GPUI_SHADERS_DIR.
#
#   ./build-windows.sh [--debug] [--out <dir>] [--no-prune]
#
# After a build it frees the disk (unless --no-prune): the exe it replaced,
# the host's own builds (target/debug, target/release: cargo test and check,
# made again when they run) and, in the Windows build, the older builds of
# this workspace's own crates (the newest stays, so the next build is quick).
#
# Needs the Rust release GPUI tracks (rustup update stable).
set -eu

here=$(cd "$(dirname "$0")" && pwd)
target=x86_64-pc-windows-gnullvm
profile=release
out="$here/dist"
prune=1
while [ $# -gt 0 ]; do
	case "$1" in
	--debug) profile=debug ;;
	--no-prune) prune=0 ;;
	--out)
		out=$2
		shift
		;;
	*)
		echo "usage: $0 [--debug] [--out <dir>] [--no-prune]" >&2
		exit 2
		;;
	esac
	shift
done

: "${LLVM_MINGW:=$(ls -d "$HOME"/.local/toolchains/llvm-mingw-*-x86_64 2>/dev/null | tail -n 1)}"
if [ -z "$LLVM_MINGW" ] || [ ! -x "$LLVM_MINGW/bin/x86_64-w64-mingw32-clang" ]; then
	echo "llvm-mingw not found: unpack a release under ~/.local/toolchains or set LLVM_MINGW" >&2
	exit 1
fi
if ! rustup target list --installed | grep -qx "$target"; then
	echo "the Rust target is missing: rustup target add $target" >&2
	exit 1
fi

export PATH="$LLVM_MINGW/bin:$PATH"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER="$LLVM_MINGW/bin/x86_64-w64-mingw32-clang"
export CC_x86_64_pc_windows_gnullvm="$LLVM_MINGW/bin/x86_64-w64-mingw32-clang"
export CXX_x86_64_pc_windows_gnullvm="$LLVM_MINGW/bin/x86_64-w64-mingw32-clang++"
export AR_x86_64_pc_windows_gnullvm="$LLVM_MINGW/bin/llvm-ar"
export RC_x86_64_pc_windows_gnullvm="$LLVM_MINGW/bin/x86_64-w64-mingw32-windres"

cd "$here"
cargo fetch --target "$target" >/dev/null

# The shaders, compiled once per GPUI version.
if [ -z "${GPUI_SHADERS_DIR:-}" ]; then
	hlsl=$(cargo metadata --format-version 1 --filter-platform "$target" |
		python3 -c 'import json,sys,os
m=json.load(sys.stdin)
p=[x for x in m["packages"] if x["name"]=="gpui_renderer_d3d11"]
print(os.path.join(os.path.dirname(p[0]["manifest_path"]),"src","shaders.hlsl") if p else "")')
	[ -n "$hlsl" ] || {
		echo "gpui_renderer_d3d11 not found in the dependencies" >&2
		exit 1
	}
	version=$(basename "$(dirname "$(dirname "$hlsl")")")
	GPUI_SHADERS_DIR="$here/target/shaders/$version"
	if [ ! -f "$GPUI_SHADERS_DIR/quad_vs.cso" ]; then
		command -v powershell.exe >/dev/null || {
			echo "no powershell.exe (not WSL): set GPUI_SHADERS_DIR to .cso files built on Windows" >&2
			exit 1
		}
		# powershell.exe reads and writes a Windows folder.
		win_tmp=$(wslpath "$(powershell.exe -NoProfile -Command '[System.IO.Path]::GetTempPath()' | tr -d '\r')")
		work="$win_tmp/termote-gpui-shaders-$$"
		mkdir -p "$work"
		cp "$hlsl" "$work/shaders.hlsl"
		cp "$here/scripts/compile-shaders.ps1" "$work/"
		powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$(wslpath -w "$work/compile-shaders.ps1")" \
			"$(wslpath -w "$work/shaders.hlsl")" "$(wslpath -w "$work/out")"
		mkdir -p "$GPUI_SHADERS_DIR"
		cp "$work"/out/*.cso "$GPUI_SHADERS_DIR/"
		rm -rf "$work"
	fi
fi
export GPUI_SHADERS_DIR

if [ "$profile" = release ]; then
	cargo build --release --target "$target" -p termote-gpui
else
	cargo build --target "$target" -p termote-gpui
fi

mkdir -p "$out"
cp "target/$target/$profile/termote-gpui.exe" "$out/termote-gpui.exe.new"
# A running copy keeps its file locked: move it aside first.
if [ -f "$out/termote-gpui.exe" ]; then
	mv -f "$out/termote-gpui.exe" "$out/termote-gpui.exe.old" 2>/dev/null || true
fi
mv -f "$out/termote-gpui.exe.new" "$out/termote-gpui.exe"
echo "built $out/termote-gpui.exe"

if [ "$prune" = 1 ]; then
	# A copy still running keeps its file: it goes at the next build.
	rm -f "$out/termote-gpui.exe.old" 2>/dev/null || true
	rm -rf target/debug target/release
	# Each build of our own crates leaves a new build/<crate>/<hash>: keep
	# the newest. Other crates are left alone (one may need several hashes).
	for c in termote-gpui termote_client termote_term; do
		d="target/$target/$profile/build/$c"
		[ -d "$d" ] || continue
		ls -t "$d" | tail -n +2 | while IFS= read -r h; do rm -rf "${d:?}/$h"; done
	done
	rm -rf "target/$target/$profile/incremental"
	echo "pruned: target is $(du -sh target | cut -f1)"
fi
