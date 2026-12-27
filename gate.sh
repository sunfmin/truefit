#!/bin/sh
# The gate: what must pass before anything lands.
set -eu
cd "$(dirname "$0")"
[ -d "$HOME/.cargo/bin" ] && PATH="$HOME/.cargo/bin:$PATH"
cargo fmt --all --check
cargo clippy --all-targets --quiet -- -D warnings
# The tests, measured against .slimfit/baseline.json (in place of cargo test).
slimfit check
# Every tie truefit judges without the real system (stand-ins found, their cases and faults; promises and candidates), by the truefit built here.
cargo build --quiet
./target/debug/truefit check
# The documents, each in its home and budget, against .docfit/baseline.json.
docfit check
# Check the formula and the development build.
sh -n packaging/release.sh
mkdir -p .slimfit/out
sh packaging/release-test.sh
DIST=.slimfit/out/dist packaging/release.sh dry
# Check the release build and formula offline.
need=0.1.0
said=$(sendoff --version 2>&1) || said="no sendoff: $said"
has=$(printf '%s\n' "$said" | sed -nE 's/^sendoff ([0-9]+\.[0-9]+\.[0-9]+).*/\1/p')
if [ "$(printf '%s\n' "$need" "$has" | sort -t. -k1,1n -k2,2n -k3,3n | sed -n 1p)" != "$need" ]; then
    echo "gate: \`sendoff check\` needs sendoff $need or newer, got '$said'. Run brew upgrade sunfmin/tap/sendoff (or brew install sunfmin/tap/sendoff)." >&2
    exit 1
fi
sendoff check
# A tagless build uses Cargo.toml's version, the commit count and the hash.
tagless=$PWD/.slimfit/out/tagless
rm -rf "$tagless"
git clone --quiet --no-tags . "$tagless"
CARGO_TARGET_DIR=$PWD/.slimfit/out/tagless-target cargo build --release --quiet --manifest-path "$tagless/Cargo.toml"
want="truefit $(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)+$(git -C "$tagless" rev-list --count HEAD).g$(git -C "$tagless" rev-parse --short HEAD)"
said=$(.slimfit/out/tagless-target/release/truefit --version)
[ "$said" = "$want" ] || { echo "gate: a tagless clone says '$said', not '$want'"; exit 1; }
echo "gate: ok"
