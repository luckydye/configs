#!/bin/sh
# Boots a worker VM, runs the worker with opencode on the human's Go key, then collects its results.
# usage: dispatch.sh ID A LIMIT WT RUN BASE
# Exits: 9 OPENCODE_API_KEY unset, 10 boot failed, else collect.sh's exit code. No `set -e`: the pull must run
# even when the worker failed or timed out.
ID=$1; A=$2; LIMIT=$3; WT=$4; RUN=$5; BASE=$6
JOB=$RUN/job; LOG=$RUN/$A.log
VM_NAME="$(echo "$ID" | tr '[:upper:]' '[:lower:]')-$A"

[ -n "${OPENCODE_API_KEY:-}" ] || { echo "OPENCODE_API_KEY is not set" >> "$LOG"; exit 9; }
SEED=$(mktemp -d)
git -C "$WT" bundle create -q "$SEED/repo.bundle" "ticket/$ID" "$BASE"
vm run "$VM_NAME" --wait-network --env OPENCODE_API_KEY --seed "$SEED:seed" --seed "$JOB:job" >> "$LOG" 2>&1
rc=$?; rm -rf "$SEED"; [ $rc -eq 0 ] || exit 10
# The branch name and identity go in as positional args, never interpolated: zsh treats `$VAR:x` as a history modifier.
vm run "$VM_NAME" -- sh -lc 'git clone -q --branch "$1" ~/seed/repo.bundle ~/work &&
  git -C ~/work branch "$2" "origin/$2" && git -C ~/work remote remove origin &&
  git -C ~/work config user.name "$3" && git -C ~/work config user.email "$4"' \
  sh "ticket/$ID" "$BASE" "$(git -C "$WT" config user.name)" "$(git -C "$WT" config user.email)" >> "$LOG" 2>&1 || exit 10

# The prompt goes in on stdin: in the worker's command line it would match the worker's own `pkill -f`.
vm run "$VM_NAME" -- sh -lc 'mkdir -p ~/out && cd ~/work && timeout "$1" opencode run --auto -m opencode-go/deepseek-v4.1-flash --format json < ~/job/prompt.md' sh "$LIMIT" >> "$LOG" 2>&1
echo "worker exit $?" >> "$LOG"

exec sh "$(dirname "$0")/collect.sh" "$ID" "$A" "$WT" "$RUN"
