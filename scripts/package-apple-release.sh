#!/bin/sh
# Package the iOS XCFramework and macOS arm64 static library for release.
set -eu
cd "$(dirname "$0")/.."

metadata=$(cargo metadata --locked --no-deps --format-version 1)
version=$(printf '%s\n' "$metadata" | python3 -c 'import json, sys; print(json.load(sys.stdin)["packages"][0]["version"])')
tag=${1:-v$version}
if [ "$tag" != "v$version" ]; then
    printf 'Release tag %s must match Cargo.toml version v%s\n' "$tag" "$version" >&2
    exit 1
fi

cargo build --release --locked --target aarch64-apple-darwin
./scripts/build-ios.sh

output="$PWD/target/release-assets/$tag"
staging=$(mktemp -d "$PWD/target/quill-release.XXXXXX")
trap 'rm -rf "$staging"' EXIT
mkdir -p "$output" "$staging/ios" "$staging/macos/include"

COPYFILE_DISABLE=1 cp -R target/Quill.xcframework "$staging/ios/"
cp LICENSE "$staging/ios/"
cp target/aarch64-apple-darwin/release/libquill.a LICENSE "$staging/macos/"
cp include/quill.h include/module.modulemap "$staging/macos/include/"

ios_archive="quill-$tag-ios.xcframework.zip"
macos_archive="quill-$tag-macos-arm64.zip"
(cd "$staging/ios" && zip -q -X -r "$staging/$ios_archive" Quill.xcframework LICENSE)
(cd "$staging/macos" && zip -q -X -r "$staging/$macos_archive" libquill.a include LICENSE)
unzip -tq "$staging/$ios_archive"
unzip -tq "$staging/$macos_archive"
mv "$staging/$ios_archive" "$staging/$macos_archive" "$output/"
printf '%s\n' "$output/$ios_archive" "$output/$macos_archive"
