#!/bin/sh
# Build the arm64 JNI library consumed by the Android Gradle module.
set -eu
cd "$(dirname "$0")/.."

sdk_dir=$1
output_dir=$2
ndk_version=27.2.12479018
ndk_dir=${ANDROID_NDK_HOME:-"$sdk_dir/ndk/$ndk_version"}
target=aarch64-linux-android

case "$(uname -s)" in
    Darwin) host_tag=darwin-x86_64 ;;
    Linux) host_tag=linux-x86_64 ;;
    *) printf 'Build the Android JNI library on macOS or Linux.\n' >&2; exit 1 ;;
esac

toolchain="$ndk_dir/toolchains/llvm/prebuilt/$host_tag/bin"
clang="$toolchain/${target}24-clang"
revision=$(awk '$1 == "Pkg.Revision" { print $3 }' "$ndk_dir/source.properties" 2>/dev/null || :)
if [ ! -x "$clang" ] || [ "$revision" != "$ndk_version" ]; then
    printf 'Android NDK %s is required at %s. Set ANDROID_NDK_HOME to its install directory.\n' \
        "$ndk_version" "$ndk_dir" >&2
    exit 1
fi

export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$clang"
cargo_dir="$PWD/target/android"
cargo build --locked --lib --release --target "$target" --target-dir "$cargo_dir"

lib_dir="$output_dir/arm64-v8a"
mkdir -p "$lib_dir"
temporary_lib=$(mktemp "$lib_dir/.libquill_jni.XXXXXX")
trap 'rm -f "$temporary_lib"' EXIT
"$clang" -std=c11 -O2 -Wall -Wextra -Werror -fPIC -fvisibility=hidden -shared \
    -Wl,-z,defs,-z,max-page-size=16384,-z,common-page-size=16384 \
    -Wl,--exclude-libs,ALL -Wl,--strip-debug -Wl,-soname,libquill_jni.so \
    -Iinclude android/quill/src/main/c/quill_jni.c "$cargo_dir/$target/release/libquill.a" \
    -ldl -llog -lm -o "$temporary_lib"

segments=$("$toolchain/llvm-readelf" -lW "$temporary_lib")
if ! printf '%s\n' "$segments" | awk '
    $1 == "LOAD" { count++; if ($NF != "0x4000") invalid = 1 }
    END { exit (!count || invalid) }
'; then
    printf 'Expected 16 KB alignment for every JNI library load segment.\n' >&2
    exit 1
fi

chmod 755 "$temporary_lib"
mv "$temporary_lib" "$lib_dir/libquill_jni.so"
