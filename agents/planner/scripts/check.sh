#!/bin/sh
# Runs ~/job/check.sh in a fresh VM against one ref of a repo, then deletes the VM.
# usage: check.sh VM_NAME SRC_REPO SEED_REF JOB LOG
VM_NAME=$1; SRC=$2; SEED_REF=$3; JOB=$4; LOG=$5

SEED=$(mktemp -d)
git -C "$SRC" bundle create -q "$SEED/repo.bundle" "$SEED_REF"
vm run "$VM_NAME" --wait-network --seed "$SEED:seed" --seed "$JOB:job" \
  -- sh -lc 'git clone -q --branch "$1" ~/seed/repo.bundle ~/work && cd ~/work && sh ~/job/check.sh' \
  sh "$SEED_REF" >> "$LOG" 2>&1
rc=$?
echo "check exit $rc" >> "$LOG"
rm -rf "$SEED"
vm stop "$VM_NAME" --delete >/dev/null 2>&1
exit $rc
