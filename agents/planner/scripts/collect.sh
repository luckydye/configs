#!/bin/sh
# Pulls a worker VM's commits, report, and screenshots, then deletes the VM.
# usage: collect.sh ID A WT RUN
# Exits: 11 pull failed, 12 no report, 13 dirty tree. On 11-13 the VM keeps running for inspection.
ID=$1; A=$2; WT=$3; RUN=$4
VM_NAME="$(echo "$ID" | tr '[:upper:]' '[:lower:]')-$A"
VM_BIN="$(command -v vm)"

git -C "$WT" -c protocol.ext.allow=always fetch -q \
  "ext::$VM_BIN run $VM_NAME -- %S work" "+refs/heads/*:refs/remotes/$VM_NAME/*" || exit 11
vm run "$VM_NAME" -- sh -lc 'cat ~/out/report.md' > "$RUN/$A.md" || exit 12
vm run "$VM_NAME" -- sh -lc 'cd ~/out && find . -name "*.png" | tar cf - -T -' | tar xf - -C "$RUN" -s ",^\./,$A-,"
[ -z "$(vm run "$VM_NAME" -- sh -lc 'cd ~/work && git status --porcelain')" ] || exit 13
vm stop "$VM_NAME" --delete
