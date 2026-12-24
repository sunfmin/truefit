#!/bin/sh
# One version of truefit (ADR 0003): this repo builds it; sunfmin/homebrew-tap's
# release workflow signs, notarizes and publishes it.
#
#   release.sh build <vX.Y.Z> <outdir> | cut <vX.Y.Z> | check-tag <vX.Y.Z> | dry
#
# What each does, its variables, and what the gate checks of it are the
# manual's: `truefit --help`, section "How truefit itself is made".
set -eu
cd "$(dirname "$0")/.."
PATH="$PATH:$HOME/.cargo/bin"
export PATH

REPO=https://github.com/sunfmin/truefit
TAP=sunfmin/homebrew-tap
TARGETS="aarch64-apple-darwin x86_64-apple-darwin"
DIST=${DIST:-dist}

usage() {
    echo "usage: release.sh build <vX.Y.Z> <outdir> | cut <vX.Y.Z> | dry | check-tag <vX.Y.Z>" >&2
    exit 2
}

# check_tag <tag>: a version tag vX.Y.Z, or usage.
check_tag() {
    case "$1" in
    v*[!0-9.]* | v*..* | v.* | v*.) usage ;;
    v[0-9]*.[0-9]*.[0-9]*) ;;
    *) usage ;;
    esac
    case "$1" in v*.*.*.*) usage ;; esac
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
    rm -rf "$2"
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

# push_tag <tag>: origin has <tag> on HEAD. factorium's own tag step tags
# HEAD after the cut and fails on a tag origin already holds, so a tag this
# cut pushed is taken away again when the cut ends, however it ends (end_cut).
push_tag() {
    head=$(git rev-parse HEAD)
    # An annotated tag's peeled line (^{}) comes after it: the last line is the commit.
    there=$(git ls-remote origin "refs/tags/$1" "refs/tags/$1^{}" | tail -n1 | cut -f1)
    if [ -z "$there" ]; then
        git push --quiet origin "$head:refs/tags/$1"
        pushed=yes
    elif [ "$there" != "$head" ]; then
        echo "release: origin's $1 is on $there, not HEAD ($head)" >&2
        exit 1
    fi
}

# latest_run <tag>: the id of the newest run of the tap's release.yml on
# truefit <tag>, or nothing.
latest_run() {
    gh run list -R "$TAP" --workflow release.yml --event workflow_dispatch --limit 50 \
        --json databaseId,displayTitle \
        --jq "[.[] | select(.displayTitle == \"truefit $1\") | .databaseId] | max // empty"
}

# run_jobs <run>: the run's jobs, a line each: its id and how it went:
# `skipped`, `unstarted` (GitHub gave it no runner, and it ran no step), else
# the conclusion of a job that had one, `null` while it runs. Nothing when they
# cannot be read in 5 tries: a read that fails prints the error's body on
# stdout, --jq not applied, so only one that succeeded is printed.
run_jobs() {
    for _ in 1 2 3 4 5; do
        jobs=$(gh api "repos/$TAP/actions/runs/$1/jobs" \
            --jq '.jobs[] | "\(.id) \(if .conclusion != "skipped" and (.runner_id // 0) == 0 and .steps == []
                then "unstarted" else .conclusion end)"') && echo "$jobs" && return
        echo "release: the jobs of run $1 could not be read; trying again" >&2
        sleep "${RELEASE_POLL:-5}"
    done
}

# annotations <jobs>: what GitHub says of each job, a line each: the only
# reason there is for a job that never ran, which has no log.
annotations() {
    echo "$1" | while read -r job _; do
        [ -z "$job" ] || gh api "repos/$TAP/check-runs/$job/annotations" \
            --jq '.[] | "release: " + .annotation_level + ": " + .message' </dev/null || true
    done
}

# lacked_runner <jobs>: exit 0 if a job was given no runner, and each that had
# one is green, or was cancelled with its run's others: none failed or still
# runs.
lacked_runner() {
    echo "$1" | grep -q ' unstarted$' &&
        ! echo "$1" | grep -Eqv ' (unstarted|skipped|success|cancelled)$'
}

# in_time: the cut's limit is not up.
in_time() {
    [ $(($(date +%s) - started)) -lt "$limit" ]
}

# dispatch: the tap's release.yml run on $tag, and $run its run, found as the
# newest that is not $before.
dispatch() {
    gh workflow run release.yml -R "$TAP" -f repo=truefit -f "tag=$tag"
    dispatched=yes ended= run=
    while :; do
        found=$(latest_run "$tag") || {
            echo "release: gh run list failed; trying again" >&2
            found=
        }
        [ -n "$found" ] && [ "$found" != "$before" ] && run=$found && break
        in_time || {
            echo "release: no release.yml run of truefit $tag in $TAP after ${limit}s$lost" >&2
            exit 1
        }
        sleep "${RELEASE_POLL:-5}"
    done
    echo "release: waiting for https://github.com/$TAP/actions/runs/$run"
}

# end_cut, on the cut's exit: a run it dispatched that has not completed is
# cancelled first, so no run is left building a tag that is gone; then the
# tag it pushed is taken away.
end_cut() {
    if [ "$dispatched" = yes ] && [ "$ended" != yes ]; then
        [ -n "$run" ] || run=$(latest_run "$tag") || run=
        if [ -n "$run" ] && [ "$run" != "$before" ]; then
            gh run cancel "$run" -R "$TAP" >/dev/null ||
                echo "release: could not cancel run $run: gh run cancel $run -R $TAP" >&2
        else
            echo "release: no release.yml run of truefit $tag in $TAP found to cancel" >&2
        fi
    fi
    [ "$pushed" != yes ] || git push --quiet origin ":refs/tags/$tag"
}

case "${1:-}" in
check-tag)
    [ $# -eq 2 ] || usage
    check_tag "$2"
    exit 0
    ;;
build)
    [ $# -eq 3 ] || usage
    check_tag "$2"
    build "${2#v}" "$3"
    echo "release: built truefit $version, universal, in $3"
    exit 0
    ;;
dry)
    [ $# -eq 1 ] || usage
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
    exit 0
    ;;
cut) [ $# -eq 2 ] || usage ;;
*) usage ;;
esac
check_tag "$2"
tag=$2
started=$(date +%s)
# Room for the build, a run GitHub gives no runner (it gave up after 900s to
# 1530s) and a green one (about 200s); for two such runs when it gives up early.
limit=${RELEASE_WAIT_LIMIT:-2400}
# lost: what a cut that fails adds to its reason once a run got no runner.
# A cut that gives up only for want of a runner exits 75 (EX_TEMPFAIL), on
# which factorium cuts again later by itself; any other failure exits 1.
pushed= dispatched= ended= run= before= lost=
trap end_cut EXIT

# Built here first: a tag goes out only on a commit that builds at its version.
build "${tag#v}" "$DIST"
before=$(latest_run "$tag")
push_tag "$tag"
dispatch
while :; do
    state=$(gh run view "$run" -R "$TAP" --json status,conclusion --jq '.status + " " + .conclusion') || {
        echo "release: gh run view $run failed; trying again" >&2
        state=
    }
    case "$state" in
    "completed success")
        ended=yes
        break
        ;;
    completed*)
        ended=yes code=1
        ran=$(run_jobs "$run")
        annotations "$ran" >&2
        # One that lacked a runner ends in failure: one cancelled was stopped
        # by someone, and is not run again.
        if [ "$state" = "completed failure" ] && lacked_runner "$ran"; then
            lost="${lost:-; GitHub gave no runner to run} $run"
            if in_time; then
                echo "release: run $run of truefit $tag ended '$state', a job of it never given a runner: running it again" >&2
                sleep "${RELEASE_POLL:-15}"
                before=$run
                dispatch
                continue
            fi
            code=75
        fi
        echo "release: run $run of truefit $tag ended '$state'$lost" >&2
        gh run view "$run" -R "$TAP" --log-failed >&2 || true
        exit "$code"
        ;;
    esac
    in_time || {
        echo "release: run $run of truefit $tag still '$state' after ${limit}s: gh run view $run -R $TAP$lost" >&2
        case "$state" in
        queued* | in_progress*)
            ran=$(run_jobs "$run")
            if lacked_runner "$ran"; then
                echo "release: GitHub has given a job of run $run no runner yet" >&2
                exit 75
            fi
            ;;
        esac
        exit 1
    }
    sleep "${RELEASE_POLL:-15}"
done
echo "release: truefit $tag is published ($(($(date +%s) - started))s)"
