#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# Fetches the decompiled C++ reference (behavioral oracle) at the pinned commit
# into ./reference (git-ignored). Verifies the checked-out commit before use.
set -euo pipefail

PINNED_COMMIT="cb9b7b886244a27773f66b0b19fdc2998392565e"
REPO_URL="https://github.com/k4zmu2a/SpaceCadetPinball.git"
REF_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/reference"

if [ -d "$REF_DIR/.git" ]; then
  echo "reference/ exists; fetching pinned commit..."
  git -C "$REF_DIR" fetch origin "$PINNED_COMMIT"
else
  echo "Cloning $REPO_URL into $REF_DIR ..."
  git clone --filter=blob:none "$REPO_URL" "$REF_DIR"
fi

git -C "$REF_DIR" checkout --detach --force "$PINNED_COMMIT"

ACTUAL="$(git -C "$REF_DIR" rev-parse HEAD)"
if [ "$ACTUAL" != "$PINNED_COMMIT" ]; then
  echo "ERROR: reference is at $ACTUAL, expected $PINNED_COMMIT" >&2
  exit 1
fi
echo "reference/ is at pinned commit $ACTUAL"
