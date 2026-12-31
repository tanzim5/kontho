#!/bin/sh
# Builds the language-model engine (llama.cpp plus Kontho's bridge) for a Mac with Apple silicon into src-tauri/llm.
# Needs: Xcode's command line tools and CMake. Only needed again when vendor/ changes.
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
b="$root/src-tauri/target/llm"
cmake -S "$root/vendor/kontho-llm" -B "$b" -DCMAKE_BUILD_TYPE=Release -DCMAKE_OSX_ARCHITECTURES=arm64 -DCMAKE_OSX_DEPLOYMENT_TARGET=14.6
cmake --build "$b" --target kontho_llm -j "$(sysctl -n hw.ncpu)"
mkdir -p "$root/src-tauri/llm"
cp "$(find "$b" -name libkontho_llm.dylib | head -1)" "$root/src-tauri/llm/"
strip -x "$root/src-tauri/llm/libkontho_llm.dylib"
ls -l "$root/src-tauri/llm"
otool -L "$root/src-tauri/llm/libkontho_llm.dylib"
