#!/bin/sh
# Package the arm64 Android AAR for release.
set -eu
cd "$(dirname "$0")/.."

metadata=$(cargo metadata --locked --no-deps --format-version 1)
version=$(printf '%s\n' "$metadata" | python3 -c 'import json, sys; print(json.load(sys.stdin)["packages"][0]["version"])')
tag=${1:-v$version}
if [ "$#" -gt 0 ]; then
    shift
fi
if [ "$tag" != "v$version" ]; then
    printf 'Release tag %s must match Cargo.toml version v%s\n' "$tag" "$version" >&2
    exit 1
fi

./android/gradlew -p android :quill:assembleRelease "$@"

output="$PWD/target/release-assets/$tag"
staging=$(mktemp -d "$PWD/target/quill-aar.XXXXXX")
trap 'rm -rf "$staging"' EXIT
mkdir -p "$output" "$staging/META-INF"
archive="quill-$tag-android.aar"
cp android/quill/build/outputs/aar/quill-release.aar "$staging/$archive"
cp LICENSE "$staging/META-INF/LICENSE"
(cd "$staging" && zip -q -X "$archive" META-INF/LICENSE)

unzip -tq "$staging/$archive"
entries=$(unzip -Z1 "$staging/$archive")
native_files=$(printf '%s\n' "$entries" | awk '/^jni\/.*\.so$/')
if [ "$native_files" != "jni/arm64-v8a/libquill_jni.so" ]; then
    printf 'Unexpected JNI library entries in %s:\n%s\n' "$archive" "$native_files" >&2
    exit 1
fi
mv "$staging/$archive" "$output/$archive"
printf '%s\n' "$output/$archive"
