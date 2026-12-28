#!/bin/sh
# Fetches the speech model and its engine (about 690 MB) and checks every file.
# Usage: scripts/get-voice.sh [folder]     The folder has to be called "voice" and lie next to the meow program.
set -e
to="${1:-$(dirname "$0")/../target/release/voice}"
model="https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/1ab9323565ddb038682214b292f588070a538ce2"
engine="https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.12.20/sherpa-onnx-v1.12.20"
if [ "$(uname)" = Darwin ]; then
  engine="$engine-osx-universal2-shared-no-tts.tar.bz2"
  engine_sum=1d0f6fdda1f8d9d785be70359f62f56c135016711ee739e9616861e47e00fc7c
  libraries="libsherpa-onnx-c-api.dylib libonnxruntime.1.17.1.dylib"
else
  engine="$engine-linux-x64-shared.tar.bz2"
  engine_sum=13a2c502f5ef373f514a5fc5c5ad03cc0798dcb564a6f8cbd54f8f6ce9e47462
  libraries="libsherpa-onnx-c-api.so libonnxruntime.so"
fi
for p in curl bzip2; do command -v $p >/dev/null || { echo "$p is missing. On Ubuntu: sudo apt install $p"; exit 1; }; done
mkdir -p "$to"

sum() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
ok() { [ -e "$1" ] && [ "$(sum "$1")" = "$2" ]; }
get() { # address, file, sha256
  ok "$2" "$3" && return
  echo "Fetching $(basename "$2")"
  curl -fL --retry 3 -o "$2.part" "$1"
  ok "$2.part" "$3" || { echo "$(basename "$2") did not arrive as it should. Nothing was kept."; rm -f "$2.part"; exit 1; }
  mv "$2.part" "$2"
}

get "$model/encoder.int8.onnx" "$to/encoder.int8.onnx" a32b12d17bbbc309d0686fbbcc2987b5e9b8333a7da83fa6b089f0a2acd651ab
get "$model/decoder.int8.onnx" "$to/decoder.int8.onnx" b6bb64963457237b900e496ee9994b59294526439fbcc1fecf705b31a15c6b4e
get "$model/joiner.int8.onnx" "$to/joiner.int8.onnx" 7946164367946e7f9f29a122407c3252b680dbae9a51343eb2488d057c3c43d2
get "$model/tokens.txt" "$to/tokens.txt" ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d
missing=
for l in $libraries; do [ -e "$to/$l" ] || missing=yes; done
if [ -n "$missing" ]; then
  get "$engine" "$to/engine.tar.bz2" "$engine_sum"
  mkdir -p "$to/engine"
  tar xjf "$to/engine.tar.bz2" -C "$to/engine" --strip-components=1
  for l in $libraries; do mv "$to/engine/lib/$l" "$to/$l"; done
  rm -r "$to/engine" "$to/engine.tar.bz2"
fi
echo "Voice is ready in $to"
