#!/bin/sh
# Check the formula with stand-ins for cargo, lipo and rustup.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
t=$(mktemp -d)
trap 'rm -rf "$t"' EXIT
mkdir -p "$t/bin" "$t/repo/packaging"
cp "$here/release.sh" "$t/repo/packaging/"
cp "$here/../Cargo.toml" "$t/repo/"
cat >"$t/bin/cargo" <<'EOF'
#!/bin/sh
for a; do case "$prev" in --target) target=$a ;; esac; prev=$a; done
mkdir -p "target/$target/release"
printf '#!/bin/sh\necho "truefit %s"\n' "$TRUEFIT_RELEASE" >"target/$target/release/truefit"
chmod +x "target/$target/release/truefit"
EOF
cat >"$t/bin/lipo" <<'EOF'
#!/bin/sh
case "$1" in -archs) echo "x86_64 arm64" ;; -create) cp "$4" "$3" ;; esac
EOF
printf '#!/bin/sh\n' >"$t/bin/rustup"
chmod +x "$t/bin/"*
cd "$t/repo"

fail() { echo "release-test: $*" >&2; cat "$t/out" >&2; exit 1; }

# The formula's desc is Cargo.toml's description; with the repo's agent skill
# it carries the audience marker once.
mkdir -p skills/truefit
cp "$here/../skills/truefit/SKILL.md" skills/truefit/
desc=$(sed -n 's/^description = "\(.*\)"$/\1/p' Cargo.toml)
env -i PATH="$t/bin:$PATH" HOME="$HOME" packaging/release.sh build v1.2.3 "$t/dist" >"$t/out" 2>&1 \
    || fail "build fails"
grep -qx "  desc \"$desc\"" "$t/dist/truefit.rb" || fail "the formula's desc is not '$desc'"
[ "$(grep -c '^# audience: agent$' "$t/dist/truefit.rb")" = 1 ] || fail "the formula lacks '# audience: agent' once"

# The dry run refuses a desc no formula may carry, before it builds.
long=$(printf 'Keeps %080d' 0)
for bad in "" "The x binary: parses a command" "truefit keeps tests true" "Keeps tests true." "$long"; do
    sed "s/^description = .*/description = \"$bad\"/" "$here/../Cargo.toml" >Cargo.toml
    if env -i PATH="$t/bin:$PATH" HOME="$HOME" packaging/release.sh dry >"$t/out" 2>&1; then
        fail "the dry run takes the desc '$bad'"
    fi
    grep -q "^release: Cargo.toml's description" "$t/out" || fail "the dry run does not say why '$bad' is refused"
done
echo "release-test: ok"
