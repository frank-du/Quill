#!/bin/sh
# Build Quill for iOS devices and Apple Silicon simulators, with the C header.
set -eu
cd "$(dirname "$0")/.."

cargo build --release --locked --target aarch64-apple-ios
cargo build --release --locked --target aarch64-apple-ios-sim

# Assemble in a temporary directory so a failed build leaves the prior artifact intact.
output="$PWD/target/Quill.xcframework"
staging="$(mktemp -d "$PWD/target/quill-xcframework.XXXXXX")"
trap 'rm -rf "$staging"' EXIT HUP INT TERM
xcodebuild -create-xcframework \
    -library "$PWD/target/aarch64-apple-ios/release/libquill.a" -headers "$PWD/include" \
    -library "$PWD/target/aarch64-apple-ios-sim/release/libquill.a" -headers "$PWD/include" \
    -output "$staging/Quill.xcframework"
rm -rf "$output"
mv "$staging/Quill.xcframework" "$output"
printf '%s\n' "$output"
