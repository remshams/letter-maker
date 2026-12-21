#!/bin/sh
# Builds the skill as a zip for one system: ./package.sh aarch64-apple-darwin
# From Linux to macOS this needs zig and cargo-zigbuild.
set -eu
cd "$(dirname "$0")"
target=${1:-$(rustc -vV | sed -n 's/^host: //p')}
case "$target" in
  *apple*) if [ "$(uname)" = Darwin ]; then cargo build --release --target "$target"; else cargo zigbuild --release --target "$target"; fi ;;
  *) cargo build --release --target "$target" ;;
esac
rm -rf "dist/$target"
mkdir -p "dist/$target/letter-maker/bin"
cp -R skill/. "dist/$target/letter-maker/"
cp "${CARGO_TARGET_DIR:-target}/$target/release/letter-maker" "dist/$target/letter-maker/bin/"
mkdir -p "dist/$target/letter-maker/licenses"
cp LICENSE fonts/OFL-*.txt "dist/$target/letter-maker/licenses/"
(cd "dist/$target" && python3 -m zipfile -c "../letter-maker-$target.zip" letter-maker)
ls -l "dist/letter-maker-$target.zip"
