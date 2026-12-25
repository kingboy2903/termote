#!/bin/sh
# Builds the GPUI desktop app for macOS as dist/Termote.app, from a clone, in
# one command:
#
#   ./build-macos.sh [--universal] [--out <dir>] [--keep-build]
#
# Needs only the Xcode Command Line Tools (xcode-select --install) and Rust
# (rustup): GPUI's Metal shaders are compiled when the app starts
# (gpui_platform's runtime_shaders feature), so full Xcode is not needed.
#
#   --universal   one app for Apple silicon and Intel (arm64 + x86_64, lipo)
#   --out <dir>   also copy Termote.app there (for example /Applications)
#   --keep-build  keep target/ (by default it is deleted after the build:
#                 a Rust build takes several GB; the next build starts over)
#
# The app is signed ad hoc (codesign -s -): fine on the Mac that built it.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
universal=0
out=
keep=0
while [ $# -gt 0 ]; do
	case "$1" in
	--universal) universal=1 ;;
	--keep-build) keep=1 ;;
	--out)
		[ $# -ge 2 ] || {
			echo "--out needs a folder" >&2
			exit 2
		}
		out=$2
		shift
		;;
	-h | --help)
		sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//'
		exit 0
		;;
	*)
		echo "usage: $0 [--universal] [--out <dir>] [--keep-build]" >&2
		exit 2
		;;
	esac
	shift
done

if [ "$(uname -s)" != Darwin ]; then
	echo "build-macos.sh builds on macOS only (for Windows: build-windows.sh)" >&2
	exit 1
fi

# The Command Line Tools: the linker, the macOS SDK (Metal, AppKit), lipo, codesign.
if ! xcode-select -p >/dev/null 2>&1 || ! xcrun --find clang >/dev/null 2>&1; then
	echo "The Xcode Command Line Tools are missing. Install them, then run this again:" >&2
	echo "  xcode-select --install" >&2
	exit 1
fi

# Rust. A new rustup install is on PATH only in a new shell: look there too.
if ! command -v cargo >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
	PATH="$HOME/.cargo/bin:$PATH"
	export PATH
fi
if ! command -v cargo >/dev/null 2>&1; then
	echo "Rust is missing. Install it with rustup (https://rustup.rs), then run this again:" >&2
	echo "  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh" >&2
	exit 1
fi

case "$(uname -m)" in
arm64) host=aarch64-apple-darwin ;;
x86_64) host=x86_64-apple-darwin ;;
*)
	echo "unknown Mac architecture: $(uname -m)" >&2
	exit 1
	;;
esac
if [ "$universal" = 1 ]; then
	targets="aarch64-apple-darwin x86_64-apple-darwin"
else
	targets=$host
fi

# The other architecture's standard library, for --universal.
if command -v rustup >/dev/null 2>&1; then
	installed=$(rustup target list --installed)
	for t in $targets; do
		if ! printf '%s\n' "$installed" | grep -qx "$t"; then
			echo "adding the Rust target $t"
			rustup target add "$t"
		fi
	done
fi

echo "building with $(rustc --version) for $targets"
# The oldest macOS the app runs on (Info.plist says the same).
min_macos=11.0
export MACOSX_DEPLOYMENT_TARGET=$min_macos

cd "$here"
target_dir=${CARGO_TARGET_DIR:-$here/target}
for t in $targets; do
	if ! cargo build --release --locked --target "$t" -p termote-gpui; then
		echo "the build failed. GPUI tracks the newest stable Rust: try 'rustup update stable' and run this again." >&2
		exit 1
	fi
done

version=$(sed -n 's/^version = "\(.*\)"/\1/p' crates/app/Cargo.toml | head -n 1)
dist="$here/dist"
app="$dist/Termote.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
exe="$app/Contents/MacOS/termote-gpui"
if [ "$universal" = 1 ]; then
	lipo -create -output "$exe" \
		"$target_dir/aarch64-apple-darwin/release/termote-gpui" \
		"$target_dir/x86_64-apple-darwin/release/termote-gpui"
else
	cp "$target_dir/$host/release/termote-gpui" "$exe"
fi
chmod 755 "$exe"
# Made by scripts/make-app-icon.mjs, with app-icon.ico (Windows).
cp crates/app/assets/app-icon.icns "$app/Contents/Resources/AppIcon.icns"
printf 'APPL????' >"$app/Contents/PkgInfo"
cat >"$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleName</key>
	<string>Termote</string>
	<key>CFBundleDisplayName</key>
	<string>Termote</string>
	<key>CFBundleExecutable</key>
	<string>termote-gpui</string>
	<key>CFBundleIdentifier</key>
	<string>app.ohnice.termote.gpui</string>
	<key>CFBundleVersion</key>
	<string>$version</string>
	<key>CFBundleShortVersionString</key>
	<string>$version</string>
	<key>CFBundleIconFile</key>
	<string>AppIcon</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>LSMinimumSystemVersion</key>
	<string>$min_macos</string>
	<key>LSApplicationCategoryType</key>
	<string>public.app-category.developer-tools</string>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>NSSupportsAutomaticGraphicsSwitching</key>
	<true/>
	<key>NSHumanReadableCopyright</key>
	<string>(c) Termote contributors</string>
</dict>
</plist>
EOF
plutil -lint "$app/Contents/Info.plist" >/dev/null

codesign --force --deep --sign - "$app"
codesign --verify "$app"
echo "built $app"

if [ -n "$out" ]; then
	mkdir -p "$out"
	rm -rf "$out/Termote.app"
	ditto "$app" "$out/Termote.app"
	echo "copied to $out/Termote.app"
fi

# The app runs the installed termote (its desktop-link); it looks where
# target.rs's find_termote does, as a Finder-started app has no shell PATH.
termote=
for c in "$(command -v termote 2>/dev/null || true)" \
	"$HOME/.local/bin/termote" \
	"${XDG_DATA_HOME:-$HOME/.local/share}/termote/current/bin/termote" \
	/opt/homebrew/bin/termote /usr/local/bin/termote; do
	if [ -n "$c" ] && [ -x "$c" ]; then
		termote=$c
		break
	fi
done
if [ -n "$termote" ]; then
	echo "the app will reach $termote ($("$termote" version 2>/dev/null | head -n 1 || true))"
else
	echo "warning: no Termote server found. The app needs Termote 2.38.0 or later on this Mac:" >&2
	echo "  brew install lamngockhuong/tap/termote" >&2
	echo "  termote start --web=false" >&2
fi

if [ "$keep" = 0 ] && [ "$target_dir" = "$here/target" ]; then
	rm -rf "$target_dir"
	echo "deleted target/ (--keep-build keeps it)"
fi
echo "open it: open \"${out:-$dist}/Termote.app\""
