#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
work="$PWD/.phase0"
tiny="$work/tiny-lite"
ort="$work/tools/$(python3 scripts/prepare.py --ort-name)"
bin="$work/bin"
mkdir -p "$bin"
if [[ ! -f "$ort/include/onnxruntime_c_api.h" || ! -f "$tiny/Cargo.toml" ]]; then
    echo "Run python3 scripts/prepare.py first" >&2
    exit 1
fi

cargo build --offline --release --features c-api --manifest-path "$tiny/Cargo.toml"
tiny_lib="$tiny/target/release"
"${CC:-cc}" -std=c11 -O3 -Wall -Wextra -Werror -c native/engine.c \
    -I"$tiny/include" -I"$ort/include" -o "$bin/engine.o"
ar rcs "$bin/libengine.a" "$bin/engine.o"

ldflags="\"-L$bin\" -lengine \"-L$tiny_lib\" -ltinyasr \"-L$ort/lib\" -lonnxruntime \"-Wl,-rpath,$ort/lib\""
if [[ "$(uname -s)" == Linux ]]; then
    ldflags="$ldflags -lgcc_s -lutil -lrt -lpthread -lm -ldl"
else
    ldflags="$ldflags -lSystem -lc -lm"
fi
CGO_ENABLED=1 CGO_LDFLAGS="$ldflags" go build -trimpath -ldflags="-s -w" -o "$bin/voice-go" go-prototype/main.go
rustc --edition 2024 -C opt-level=3 -C strip=symbols \
    -L "native=$bin" -L "native=$tiny_lib" -L "native=$ort/lib" \
    -l static=engine -l static=tinyasr -l dylib=onnxruntime \
    -C "link-arg=-Wl,-rpath,$ort/lib" -o "$bin/voice-rust" rust-prototype/src/main.rs
