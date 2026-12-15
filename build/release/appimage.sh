#!/bin/sh
# x86Sim release: assemble the AppDir from build/release/build.sh's outputs and the checkout, then pack the AppImage.
#   OUT        build.sh's output dir (default build/release/out); the AppDir and the AppImage land there
#   VERSION    release version (default: git describe of the checkout, e.g. v0.1.0-pre1-3-gabc1234)
#   UPDATE_INFO  AppImage update information (default: GitHub releases of arm64sim/arm64sim for this machine,
#              pre-releases included, zsync); "none" for no update info
# The AppImage is for the machine it is packed on: x86_64 or aarch64 (its tools, its name; build.sh builds no
# translator on aarch64, which runs the simulators natively)
#   ZSTD_LEVEL squashfs zstd level (default 19, as releases; CI's non-release builds pack faster at a lower one)
# Nothing from Apple goes in: the payload is `git ls-files` of our own dirs (the committed simulator-side binaries are
# ours, built from host/ sources) plus build outputs; check_no_apple below refuses a tree with Apple runtime/SDK files.
# Third-party tools are downloaded pinned (sha256 checked): ipsw (MIT), 7-Zip's 7zz (LGPL-2.1 + unRAR),
# and WebKit's Web Inspector frontend (BSD-2 + MIT, from a pinned WebKitGTK package: build/webinspector.sh).
set -e
X=$(cd "$(dirname "$0")/../.." && pwd)
OUT=$(cd "${OUT:-$X/build/release/out}" && pwd)
VERSION=${VERSION:-$(git -C "$X" describe --tags --always --dirty 2>/dev/null || echo 0.0.0-dev)}
VERSION=${VERSION#v}
ARCH=$(uname -m)
[ "$ARCH" = arm64 ] && ARCH=aarch64
UPDATE_INFO=${UPDATE_INFO:-gh-releases-zsync|arm64sim|arm64sim|latest-pre|arm64sim-*-$ARCH.AppImage.zsync}
ZSTD_LEVEL=${ZSTD_LEVEL:-19}
DL=$OUT/downloads
A=$OUT/AppDir
S=$A/usr/share/x86sim
P=$S/payload
DEST=$OUT/destdir/opt/x86sim/darling
mkdir -p "$DL"

IPSW_VER=3.1.741
SZ_VER=2604
RCS_VER=0.29.0
# each tool's build for this machine: its name in the release (IPSW_A, SZ_A, RCS_A) and its sha256
case $ARCH in
aarch64)
	IPSW_A=arm64 IPSW_SHA=${IPSW_SHA:-2810d5b8b1de4f92c8120f3a93627895fdb129fefa5d012fc90b96fe77c4e06e}
	SZ_A=arm64 SZ_SHA=${SZ_SHA:-5b0ac3aa91c1e3499f011d6af69d7f6b4de3ef2f011d9e2ff44c58ebd04aa388}
	RCS_A=aarch64 RCS_SHA=${RCS_SHA:-4af92c87ddf52f5f2d1258a3b4e56c7dcb8f1b2468df744976c5f139e031961f} ;;
x86_64)
	IPSW_A=x86_64 IPSW_SHA=${IPSW_SHA:-992a93c708861c14118ebd69c3493d2f5d0af08f57fb345839630ece3e227b20}
	SZ_A=x64 SZ_SHA=${SZ_SHA:-fc0327ba27e89bd086cf426dff17d77de582953cdbbc10a6576540a06853ffcd}
	RCS_A=x86_64 RCS_SHA=${RCS_SHA:-dbe85cedd8ee4217b64e9a0e4c2aef92ab8bcaaa41f20bde99781ff02e600002} ;;
*) echo "appimage: no AppImage for $ARCH (x86_64, aarch64)" >&2; exit 1 ;;
esac

fetch() {  # <url> <file> [sha256]: cached in downloads/, checked when a hash is given, the hash printed otherwise
	if [ ! -s "$DL/$2" ]; then curl -fsSL --retry 3 --retry-all-errors -o "$DL/$2.part" "$1" && mv "$DL/$2.part" "$DL/$2"; fi
	h=$(sha256sum "$DL/$2" | cut -d' ' -f1)
	if [ -n "$3" ] && [ "$3" != "$h" ]; then echo "appimage: $2: sha256 $h, expected $3" >&2; exit 1; fi
	echo "  $2 sha256 $h"
}

[ -x "$DEST/bin/darling" ] || { echo "appimage: no Darling in $OUT/destdir (run build/release/build.sh)" >&2; exit 1; }
rm -rf "$A"
mkdir -p "$P" "$S/bin"

echo "== payload (version $VERSION)"
# our files, as committed (no gitignored Apple data can come along)
git -C "$X" ls-files -z -- cli host linux tools/debug tools/dev tests/arm64 docs/RELEASE.md README.md LICENSE* \
	| (cd "$X" && xargs -0 cp -P --parents -t "$P" 2>/dev/null) || true
rm -rf "$P/linux/mtlvk/src" "$P/linux/dsc-builder"
# build outputs at the paths the scripts and the launcher expect (repo-relative)
mkdir -p "$P/linux/mtlvk/target/release" "$P/tools/launcher/target/release"
cp "$OUT/cargo-mtlvk/release/mtlvk" "$P/linux/mtlvk/target/release/"
cp "$OUT/cargo-launcher/release/x86sim" "$P/tools/launcher/target/release/"
strip --strip-debug "$P/linux/mtlvk/target/release/mtlvk" "$P/tools/launcher/target/release/"*
# arm64sim: the fork's name for the one program (x86sim stays, the same program: README, docs/ARM64.md)
ln -s x86sim "$P/tools/launcher/target/release/arm64sim"
# lavapipe for a device's GPU setting "cpu", beside mtlvk (gpus.rs finds it at <mtlvk's dir>/../lavapipe): there on every
# computer, with or without a GPU or a Vulkan driver
# (build.sh builds it; CI may restore it from its cache, on a runner without Mesa's build tools)
[ -f "$OUT/lavapipe/libvulkan_lvp.so" ] || LAVAPIPE_DL=$OUT/lavapipe-build "$X/build/lavapipe.sh" "$OUT/lavapipe"
cp -a "$OUT/lavapipe" "$P/linux/mtlvk/target/lavapipe"
echo "$VERSION" > "$S/VERSION"

echo "== Darling (installed by the setup wizard into /opt/x86sim)"
cp -a "$DEST" "$S/darling"
# libarm64jit.so keeps .symtab: the launcher reads kCodegenVersion from its g_build symbol (core/src/key.rs)
strip --strip-debug "$S/darling/libexec/darling/usr/libexec/darling/libarm64jit.so" "$S/darling/bin/darlingserver" 2>/dev/null || true
# content id: a new AppImage reinstalls Darling (one password prompt) only when Darling itself changed
DID=$(cd "$S/darling" && find . -type f -o -type l | LC_ALL=C sort | while read -r f; do
	if [ -L "$f" ]; then echo "$f -> $(readlink "$f")"; else echo "$f $(stat -c %a "$f") $(sha256sum < "$f" | cut -c1-16)"; fi
done | sha256sum | cut -c1-16)
echo "$DID" > "$S/DARLING_ID"
cp "$X/build/release/install-helper.sh" "$X/build/release/darling-userns.sh" "$X/build/release/darling-nonroot.sh" "$S/"
echo "  darling id $DID, $(du -sh "$S/darling" | cut -f1)"

echo "== tools"
fetch "https://github.com/blacktop/ipsw/releases/download/v$IPSW_VER/ipsw_${IPSW_VER}_linux_$IPSW_A.tar.gz" ipsw-$ARCH.tar.gz "$IPSW_SHA"
mkdir -p "$OUT/tmp-ipsw" && tar xzf "$DL/ipsw-$ARCH.tar.gz" -C "$OUT/tmp-ipsw" && cp "$(find "$OUT/tmp-ipsw" -name ipsw -type f | head -1)" "$S/bin/ipsw"
cp "$(find "$OUT/tmp-ipsw" -iname 'LICENSE*' | head -1)" "$S/bin/LICENSE.ipsw" 2>/dev/null || true
rm -rf "$OUT/tmp-ipsw"
fetch "https://www.7-zip.org/a/7z$SZ_VER-linux-$SZ_A.tar.xz" 7z-$ARCH.tar.xz "$SZ_SHA"
mkdir -p "$OUT/tmp-7z" && tar xJf "$DL/7z-$ARCH.tar.xz" -C "$OUT/tmp-7z" && cp "$OUT/tmp-7z/7zz" "$S/bin/7zz" && cp "$OUT/tmp-7z/License.txt" "$S/bin/LICENSE.7zip"
rm -rf "$OUT/tmp-7z"
# rcodesign: ad-hoc re-signing of device builds converted for the simulator (x86sim install X.ipa, core/src/devapp.rs)
fetch "https://github.com/indygreg/apple-platform-rs/releases/download/apple-codesign%2F$RCS_VER/apple-codesign-$RCS_VER-$RCS_A-unknown-linux-musl.tar.gz" rcodesign-$ARCH.tar.gz "$RCS_SHA"
mkdir -p "$OUT/tmp-rcs" && tar xzf "$DL/rcodesign-$ARCH.tar.gz" -C "$OUT/tmp-rcs" && cp "$OUT/tmp-rcs"/apple-codesign-*/rcodesign "$S/bin/rcodesign" && cp "$OUT/tmp-rcs"/apple-codesign-*/COPYING "$S/bin/LICENSE.rcodesign"
rm -rf "$OUT/tmp-rcs"
# x86sim runtime fetch runs `7z`
ln -s 7zz "$S/bin/7z"
# x86sim-dsc-builder: builds dyld_sim_shared_cache_arm64 on Linux for iOS 26.x runtimes (issue #363)
# (and x86sim-dsc-builder-1323 for iOS 26.0-26.3, whose dyld_sim is dyld-1323 to 1340)
[ -x "$OUT/dscbuilder/x86sim-dsc-builder" ] && [ -x "$OUT/dscbuilder/x86sim-dsc-builder-1323" ] || DSCBUILDER_DL=$OUT/dscbuilder-build "$X/build/dsc-builder.sh" "$OUT/dscbuilder"
cp "$OUT/dscbuilder/x86sim-dsc-builder" "$S/bin/x86sim-dsc-builder"
cp "$OUT/dscbuilder/x86sim-dsc-builder-1323" "$S/bin/x86sim-dsc-builder-1323"
# x86sim inspect's frontend (share/inspect.rs), so the AppImage needs no WebKitGTK; AppRun copies it next to the payload
WEBINSPECTOR_DL=$DL "$X/build/webinspector.sh" "$OUT/webinspector"
cp -a "$OUT/webinspector" "$S/webinspector"

echo "== licenses"
mkdir -p "$S/licenses"
# a submodule's license comes from its checkout, or (CI, where a component restored from its cache leaves its submodules
# unchecked-out) from what build/release/ci.sh collect kept in $OUT/parts/<component>/licenses; a missing one is an error
lic() {  # <licenses/ name> <checkout path> <component>
	if [ -f "$2" ]; then cp "$2" "$S/licenses/$1"
	elif [ -f "$OUT/parts/$3/licenses/$1" ]; then cp "$OUT/parts/$3/licenses/$1" "$S/licenses/$1"
	else echo "appimage: no $2 (check out the submodule)" >&2; exit 1; fi
}
lic darling-LICENSE "$X/external/darling/LICENSE" darling
[ "$ARCH" != x86_64 ] || lic dynarmic-LICENSE "$X/external/dynarmic/LICENSE.txt" arm64jit
if [ -f "$X/external/metal2vulkan/LICENSE" ]; then
	for f in "$X"/external/metal2vulkan/LICENSE*; do cp "$f" "$S/licenses/metal2vulkan-$(basename "$f")"; done
else lic metal2vulkan-LICENSE "$X/external/metal2vulkan/LICENSE" mtlvk; cp "$OUT"/parts/mtlvk/licenses/metal2vulkan-* "$S/licenses/"; fi
if [ "$ARCH" = x86_64 ]; then  # libarm64jit's
	cp "$X/linux/arm64jit/third_party/astcenc/LICENSE.txt" "$S/licenses/astcenc-LICENSE" 2>/dev/null || true
	cp "$X/linux/arm64jit/third_party/lzfse/LICENSE" "$S/licenses/lzfse-LICENSE" 2>/dev/null || true
fi
cp "$X/LICENSE" "$S/licenses/x86sim-LICENSE"
cp "$X/tools/dev/LICENSE" "$S/licenses/omarchy-apple-dev-LICENSE"
cp "$S/webinspector/LICENSE" "$S/licenses/webinspector-LICENSE"
cp "$P/linux/mtlvk/target/lavapipe/LICENSE" "$S/licenses/lavapipe-LICENSE"
cp "$OUT/dscbuilder/LICENSE" "$S/licenses/dscbuilder-LICENSE"
cp "$X/NOTICE" "$S/NOTICE"

echo "== Apple content check"
# no Apple runtime / SDK / host data: none of their marker paths, no dyld shared cache
bad=$(find "$A" \( -name 'dyld_sim_shared_cache_*' -o -name '*.simruntime' -o -name 'iPhoneSimulator.sdk' -o -name 'MacOSX.sdk' \
	-o -name 'GeoServicesData' -o -name 'RuntimeRoot' -o -path '*/CoreSimulator/Profiles/*' \) -print | head -5)
[ -z "$bad" ] || { echo "appimage: refusing, Apple content found:"; echo "$bad"; exit 1; } >&2

echo "== AppDir"
cp "$X/build/release/AppRun" "$A/AppRun"
chmod +x "$A/AppRun"
cp "$X/build/release/x86sim.desktop" "$A/x86sim.desktop"
cp "$X/build/release/x86sim.png" "$A/x86sim.png"
mkdir -p "$A/usr/share/icons/hicolor/256x256/apps" "$A/usr/share/applications"
cp "$X/build/release/x86sim.png" "$A/usr/share/icons/hicolor/256x256/apps/"
cp "$X/build/release/x86sim.desktop" "$A/usr/share/applications/"
ln -s x86sim.png "$A/.DirIcon"

echo "== pack"
fetch https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$ARCH.AppImage appimagetool-$ARCH.AppImage "${APPIMAGETOOL_SHA:-}"
chmod +x "$DL/appimagetool-$ARCH.AppImage"
NAME=arm64sim-$VERSION-$ARCH.AppImage
rm -f "$OUT/$NAME" "$OUT/$NAME.zsync"
set -- --comp zstd --mksquashfs-opt -Xcompression-level --mksquashfs-opt "$ZSTD_LEVEL" --no-appstream
[ "$UPDATE_INFO" = none ] || set -- "$@" -u "$UPDATE_INFO"
(cd "$OUT" && ARCH=$ARCH APPIMAGE_EXTRACT_AND_RUN=1 "$DL/appimagetool-$ARCH.AppImage" "$@" "$A" "$OUT/$NAME") > "$OUT/appimagetool.log" 2>&1 \
	|| { tail -30 "$OUT/appimagetool.log"; exit 1; }
(cd "$OUT" && sha256sum "$NAME" $( [ -f "$NAME.zsync" ] && echo "$NAME.zsync") > SHA256SUMS)
echo "$OUT/$NAME ($(du -h "$OUT/$NAME" | cut -f1))"
