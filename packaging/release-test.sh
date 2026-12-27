#!/bin/sh
# Checks `release.sh cut` without building or publishing (gate.sh runs it):
# cargo, lipo, rustup and gh are faked, origin is a bare repo here. The cut
# dispatches the tap's workflow, waits for that run and fails with its log and
# annotations when it fails; a run with a job GitHub never gave a runner, and
# none that ran and failed, is dispatched again on the same tag. A failed
# poll is retried. Success keeps the tag on origin. Failure cancels any
# unfinished run before removing the tag, and leaves existing tags alone.
# Exit 75 means no runner was available, 1 any other failure.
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
# gh: `workflow run` makes run <n+1>, which `run view` reports as $RUN_ENDS
# after failing with HTTP 500 as many times as $s.fails says, its jobs being
# $JOBS. A run up to number $s.lost ends in failure, its jobs being
# $LOST_JOBS. The first read of each run's jobs fails as
# gh api does, the error's body on stdout with no newline. `run cancel` is
# logged with whether origin still had the tag then.
cat >"$t/bin/gh" <<'EOF'
#!/bin/sh
s=$FAKE_GH
for jq; do :; done # --jq's filter comes last
# lost <run>: it is one of those up to number $s.lost.
lost() { [ "$1" -le "$(cat "$s.lost" 2>/dev/null || echo 0)" ]; }
case "$1 $2" in
"workflow run") echo "$*" >>"$s.calls"; echo $(( $(cat "$s.n") + 1 )) >"$s.n" ;;
"run list") n=$(cat "$s.n"); [ "$n" = 0 ] || echo "$n" ;;
"run cancel")
    there=$(git ls-remote "$FAKE_ORIGIN" refs/tags/v1.2.3 | cut -f1)
    echo "run cancel $3 tag:${there:+there}" >>"$s.calls" ;;
"run view")
    case "$*" in *--log-failed*) echo "the run's failed log"; exit 0 ;; esac
    f=$(cat "$s.fails" 2>/dev/null || echo 0)
    if [ "$f" -gt 0 ]; then
        echo $((f - 1)) >"$s.fails"
        echo "HTTP 500: Internal Server Error" >&2
        exit 1
    fi
    if lost "$3"; then echo "completed failure"; else echo "$RUN_ENDS"; fi ;;
"api repos/sunfmin/homebrew-tap/actions/runs/"*/jobs)
    n=${2%/jobs} n=${n##*/}
    if [ ! -f "$s.read-$n" ]; then
        : >"$s.read-$n"
        printf '{"message":"Server Error","status":"502"}'
        echo "gh: Server Error (HTTP 502)" >&2
        exit 1
    fi
    if lost "$n"; then JOBS=$LOST_JOBS; fi
    echo "{\"jobs\": [$JOBS]}" | jq -r "$jq" ;;
"api repos/sunfmin/homebrew-tap/check-runs/90/annotations")
    echo '[{"annotation_level": "failure", "message": "The job was not acquired by Runner of type hosted"}]' | jq -r "$jq" ;;
"api repos/sunfmin/homebrew-tap/check-runs/91/annotations")
    echo '[{"annotation_level": "failure", "message": "Process completed with exit code 1."}]' | jq -r "$jq" ;;
"api repos/sunfmin/homebrew-tap/check-runs/9"[2-5]"/annotations") echo '[]' | jq -r "$jq" ;;
*) echo "the fake gh has no: $*" >&2; exit 1 ;;
esac
EOF
chmod +x "$t/bin/"*
git init -q --bare "$t/origin.git"
# origin logs each tag pushed to it, not one taken away.
cat >"$t/origin.git/hooks/post-receive" <<EOF
#!/bin/sh
while read -r _ new ref; do case \$new in *[!0]*) echo "pushed \$ref" >>"$t/gh.calls" ;; esac; done
EOF
chmod +x "$t/origin.git/hooks/post-receive"
cd "$t/repo"
git init -q && git config user.email t@t && git config user.name t
git add . && git commit -q -m one
git remote add origin "$t/origin.git"
head=$(git rev-parse HEAD)

# A run's job as GitHub's API says it: one given no runner until GitHub gave
# up, one that ran and failed, one that ran green, one skipped, one waiting
# for its runner, and one running.
UNSTARTED='{"id": 90, "conclusion": "cancelled", "runner_id": 0, "steps": []}'
FAILED='{"id": 91, "conclusion": "failure", "runner_id": 7, "steps": [{"name": "Build"}]}'
GREEN='{"id": 92, "conclusion": "success", "runner_id": 7, "steps": [{"name": "Test"}]}'
SKIPPED='{"id": 93, "conclusion": "skipped", "runner_id": null, "steps": []}'
QUEUED='{"id": 94, "conclusion": null, "runner_id": null, "steps": []}'
RUNNING='{"id": 95, "conclusion": null, "runner_id": 7, "steps": [{"name": "Build"}]}'

# run_cut <how its runs end> [<limit>]: set JOBS or LOST_JOBS for it in a
# subshell, as sh keeps a variable set before a function call.
run_cut() {
    # Nothing of the host's environment but PATH and HOME: a cut needs only
    # gh (faked here), never a tap token.
    env -i PATH="$t/bin:$PATH" HOME="$HOME" FAKE_GH="$t/gh" FAKE_ORIGIN="$t/origin.git" RELEASE_POLL=0 \
        RELEASE_WAIT_LIMIT="${2:-20}" RUN_ENDS="$1" \
        JOBS="${JOBS-$FAILED}" LOST_JOBS="${LOST_JOBS:-$UNSTARTED}" \
        packaging/release.sh cut v1.2.3 >"$t/out" 2>&1
}
# cut_exits <code> <how its runs end> [<limit>]
cut_exits() {
    want=$1 got=0
    shift
    run_cut "$@" || got=$?
    [ "$got" = "$want" ] || fail "a cut whose runs end '$1' (limit ${2:-20}s) exits $got, not $want"
}
fail() { echo "release-test: $*" >&2; cat "$t/out" >&2; exit 1; }
# logged <n> <line's start>: the last cut's calls hold it n times.
logged() {
    [ "$(grep -c "^$2" "$t/gh.calls")" = "$1" ] || fail "not $1 of '$2' in: $(cat "$t/gh.calls")"
}
tagged() { git ls-remote "$t/origin.git" refs/tags/v1.2.3 | cut -f1; }
# Check the published tag, then clear the fixture for the next case.
published() {
    [ "$(tagged)" = "$head" ] || fail "the published tag is not on HEAD on origin"
    [ -z "$(git tag)" ] || fail "the cut created a local tag"
    git --git-dir="$t/origin.git" update-ref -d refs/tags/v1.2.3 "$head"
}

echo 0 >"$t/gh.n"
run_cut "completed success" || fail "a run that succeeds fails the cut"
grep -qx "workflow run release.yml -R sunfmin/homebrew-tap -f repo=truefit -f tag=v1.2.3" "$t/gh.calls" \
    || fail "the cut ran '$(cat "$t/gh.calls")'"
published

# A run whose step failed fails the cut at once, and says why.
: >"$t/gh.calls"
cut_exits 1 "completed failure"
logged 1 "workflow run"
grep -q "the run's failed log" "$t/out" || fail "a failed run's log is not printed"
grep -qx "release: failure: Process completed with exit code 1." "$t/out" \
    || fail "a failed run's annotations are not printed"
[ -z "$(tagged)" ] || fail "the tag of a failed cut is still on origin"

# Two runs GitHub gives no runner, then one that succeeds: one tag push.
: >"$t/gh.calls"
echo $(($(cat "$t/gh.n") + 2)) >"$t/gh.lost"
run_cut "completed success" || fail "a run never given a runner fails the cut"
logged 3 "workflow run"
logged 1 "pushed refs/tags/v1.2.3"
logged 0 "run cancel"
[ "$(grep -c "^release: failure: The job was not acquired" "$t/out")" = 2 ] \
    || fail "the cut does not say why it ran each lost run again"
published

# With no time left it is not run again, and the cut names it.
: >"$t/gh.calls"
n=$(($(cat "$t/gh.n") + 1))
echo "$n" >"$t/gh.lost"
cut_exits 75 "completed success" 0
logged 1 "workflow run"
logged 0 "run cancel"
grep -q "GitHub gave no runner to run $n\$" "$t/out" || fail "the cut does not name the lost run"
[ -z "$(tagged)" ] || fail "the tag of a cut given no runner is still on origin"

# Every run lacks a runner until the limit.
echo 999999 >"$t/gh.lost"
cut_exits 75 "completed success" 2
[ -z "$(tagged)" ] || fail "the tag of a cut never given a runner is still on origin"

# A lost run, then one that ran and failed: the failure is the repo's to see.
: >"$t/gh.calls"
echo $(($(cat "$t/gh.n") + 1)) >"$t/gh.lost"
cut_exits 1 "completed failure"
logged 2 "workflow run"

# A run whose release job alone had no runner, its fits jobs green, is run
# again, and exits 75 at the limit.
alone="$GREEN, $SKIPPED, $UNSTARTED"
: >"$t/gh.calls"
echo $(($(cat "$t/gh.n") + 1)) >"$t/gh.lost"
(LOST_JOBS=$alone run_cut "completed success") || fail "a run whose release job alone had no runner fails the cut"
logged 2 "workflow run"
logged 1 "pushed refs/tags/v1.2.3"
logged 0 "run cancel"
published
: >"$t/gh.calls"
(JOBS=$alone cut_exits 75 "completed failure" 0)
logged 1 "workflow run"
[ -z "$(tagged)" ] || fail "the tag of a cut whose release job had no runner is still on origin"

# A job that ran and failed is the repo's to see, whatever another lacked; so
# is a run no job of which waited for a runner, or that has no job.
for jobs in "$FAILED, $SKIPPED" "$GREEN, $FAILED" "$FAILED, $UNSTARTED" "$GREEN, $SKIPPED" ""; do
    : >"$t/gh.calls"
    (JOBS=$jobs cut_exits 1 "completed failure") || fail "its jobs were: $jobs"
    logged 1 "workflow run"
    [ -z "$(tagged)" ] || fail "the tag of a failed cut is still on origin"
done

# One cancelled in the queue had no runner, but someone stopped it.
for jobs in "$UNSTARTED" "$alone"; do
    : >"$t/gh.calls"
    (JOBS=$jobs cut_exits 1 "completed cancelled")
    logged 1 "workflow run"
done

# A transient API error while the run is fine does not end the cut.
echo 2 >"$t/gh.fails"
run_cut "completed success" || fail "two HTTP 500s from gh run view fail the cut"
[ "$(cat "$t/gh.fails")" = 0 ] || fail "the cut did not poll past the errors"
published

# The limit passes with a job waiting for its runner and none running: the run
# is cancelled while the tag is still there, then the tag is taken away.
# timed_out <code> <state>: a cut whose run is still so at the limit.
timed_out() {
    : >"$t/gh.calls"
    cut_exits "$1" "$2" 0
    grep -q "still '$2'" "$t/out" || fail "the cut does not say the run is still '$2'"
    n=$(cat "$t/gh.n")
    grep -qx "run cancel $n tag:there" "$t/gh.calls" \
        || fail "run $n was not cancelled before the tag went: '$(cat "$t/gh.calls")'"
    [ -z "$(tagged)" ] || fail "the tag of a timed-out cut is still on origin"
}
(JOBS=$QUEUED timed_out 75 "queued ")
(JOBS="$GREEN, $QUEUED" timed_out 75 "in_progress ")

# With a job on its runner, whatever another waits for, or one that failed, or
# the run in a state gh cannot say, it is 1.
for jobs in "$RUNNING" "$GREEN, $RUNNING" "$RUNNING, $QUEUED" "$FAILED, $QUEUED"; do
    (JOBS=$jobs timed_out 1 "in_progress ") || fail "its jobs were: $jobs"
done
echo 1 >"$t/gh.fails"
(JOBS=$QUEUED cut_exits 1 "queued " 0)

# An existing annotated tag on HEAD survives both success and failure.
git tag -a v1.2.3 -m v1.2.3
git push -q origin refs/tags/v1.2.3
original=$(git rev-parse refs/tags/v1.2.3)
git tag -d v1.2.3 >/dev/null
run_cut "completed success" || fail "a tag origin has on HEAD fails the cut"
[ "$(tagged)" = "$original" ] || fail "the cut changed an existing tag"
cut_exits 1 "completed failure"
[ "$(tagged)" = "$original" ] || fail "a failed cut changed an existing tag"

git commit -q --allow-empty -m two
if run_cut "completed success"; then fail "a tag origin has on another commit passes the cut"; fi
grep -q "not HEAD" "$t/out" || fail "the cut does not say the tag is on $head"
[ "$(tagged)" = "$original" ] || fail "the cut moved a tag on another commit"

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
