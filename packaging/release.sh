#!/bin/sh
# sendoff and the tap call build with a version tag and an output directory.
# The tap has it signed and notarized, and publishes it. The gate also runs dry to check
# the development version.
set -eu
cd "$(dirname "$0")/.."
PATH="$PATH:$HOME/.cargo/bin"
export PATH

REPO=https://github.com/sunfmin/truefit
TARGETS="aarch64-apple-darwin x86_64-apple-darwin"

usage() {
    echo "usage: release.sh build <vX.Y.Z> <outdir> | dry" >&2
    exit 2
}

# check_desc <desc>: exits 1, saying why, on a desc a formula must not
# carry: empty, over 80 characters, starting with the tool's name, saying
# `binary` or `parses a command`, or ending with a period.
check_desc() {
    why=
    case "$1" in
    "") why="is empty" ;;
    [Tt]ruefit*) why="starts with the tool's name" ;;
    *binary* | *"parses a command"*) why="says 'binary' or 'parses a command'" ;;
    *.) why="ends with a period" ;;
    esac
    [ -n "$why" ] || [ ${#1} -le 80 ] || why="is over 80 characters"
    [ -z "$why" ] || {
        echo "release: Cargo.toml's description '$1' $why" >&2
        exit 1
    }
}

# build <release or empty> <outdir>: the universal binary and the formula in
# <outdir>; answers (in $version) the version the binary says. An empty
# release builds the development form.
build() {
    # The formula's desc is Cargo.toml's description, its one home, checked
    # before anything is built.
    desc=$(sed -n 's/^description = "\(.*\)"$/\1/p' Cargo.toml | head -n1)
    check_desc "$desc"
    # The repo holds its agent skill: the formula says it is an agent tool.
    audience=
    [ ! -f skills/truefit/SKILL.md ] || audience="# audience: agent
"
    rustup target add $TARGETS >/dev/null 2>&1 || true
    # build.rs takes a set TRUEFIT_RELEASE, even an empty one, as the version.
    if [ -n "$1" ]; then export TRUEFIT_RELEASE="$1"; else unset TRUEFIT_RELEASE; fi
    slices=
    for target in $TARGETS; do
        cargo build --release --locked --quiet -p truefit --target "$target"
        slices="$slices target/$target/release/truefit"
    done
    mkdir -p "$2"
    # shellcheck disable=SC2086 # the slices are paths without spaces
    lipo -create -output "$2/truefit" $slices
    archs=$(lipo -archs "$2/truefit")
    [ "$archs" = "x86_64 arm64" ] || {
        echo "release: $2/truefit holds '$archs', not 'x86_64 arm64'" >&2
        exit 1
    }
    version=$("$2/truefit" --version | sed 's/^truefit //')
    [ -z "$1" ] || [ "$version" = "$1" ] || {
        echo "release: $2/truefit --version says 'truefit $version', not 'truefit $1'" >&2
        exit 1
    }
    # The crate's license, as Cargo.toml states it: the formula says the same.
    license=$(sed -n 's/^license = "\(.*\)"$/\1/p' Cargo.toml | head -n1)
    [ -n "$license" ] || {
        echo "release: Cargo.toml states no license" >&2
        exit 1
    }
    cat >"$2/truefit.rb" <<FORMULA
${audience}class Truefit < Formula
  desc "$desc"
  homepage "$REPO"
  license "$license"
  version "$version"

  on_macos do
    url "@URL@"
    sha256 "@SHA256@"
  end

  on_linux do
    on_arm do
      url "https://github.com/sunfmin/homebrew-tap/releases/download/truefit-v$version/truefit-$version-linux-arm64.tar.gz"
      sha256 "@FIT_ARM64_SHA256@"
    end
    on_intel do
      url "https://github.com/sunfmin/homebrew-tap/releases/download/truefit-v$version/truefit-$version-linux-x86_64.tar.gz"
      sha256 "@FIT_X86_64_SHA256@"
    end
  end

  def install
    bin.install "truefit"
  end

  test do
    assert_equal "truefit #{version}", shell_output("#{bin}/truefit --version").strip
  end
end
FORMULA
    ruby -c "$2/truefit.rb" >/dev/null
    grep -qx "  license \"$license\"" "$2/truefit.rb" || {
        echo "release: $2/truefit.rb does not declare license \"$license\"" >&2
        exit 1
    }
}

case "${1:-}" in
build)
    [ $# -eq 3 ] || usage
    case "$2" in
    v*[!0-9.]* | v*.*.*.*) usage ;;
    v[0-9]*.[0-9]*.[0-9]*) ;;
    *) usage ;;
    esac
    build "${2#v}" "$3"
    echo "release: built truefit $version, universal, in $3"
    ;;
dry)
    [ $# -eq 1 ] || usage
    DIST=${DIST:-dist}
    build "" "$DIST"
    case "$version" in
    *[!0-9a-z.+]* | *+*+*) dev=no ;;
    [0-9]*.[0-9]*.[0-9]*+[0-9]*.g[0-9a-f]*) dev=yes ;;
    *) dev=no ;;
    esac
    [ "$dev" = yes ] || {
        echo "release: $DIST/truefit --version says '$version', not X.Y.Z+<commits>.g<commit>[.dirty]" >&2
        exit 1
    }
    echo "release: dry ok (truefit $version, universal, $DIST)"
    ;;
*) usage ;;
esac
