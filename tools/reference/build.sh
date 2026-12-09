#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# Builds the reference tooling headlessly:
#   - fetches/patches the reference (test-only instrumentation),
#   - builds the scenario-runner CLI (sc-runner) and the table-graph dump tool
#     (sc-table-dump) with SDL_VIDEODRIVER=dummy and no audio output.
# Game data is expected at $SCP_GAME_FILES (default: game_files/game_resources).
set -euo pipefail

TOOL_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$TOOL_DIR/../.." && pwd)"
BUILD_DIR="$TOOL_DIR/build"
export SCP_GAME_FILES="${SCP_GAME_FILES:-$REPO_ROOT/game_files/game_resources}"

export SDL_VIDEODRIVER=dummy
export SDL_AUDIODRIVER=dummy

echo "==> Applying test-only patches"
python3 "$TOOL_DIR/patches/apply.py"

echo "==> Configuring (build dir: $BUILD_DIR)"
cmake -S "$TOOL_DIR/reference" -B "$BUILD_DIR" -DCMAKE_BUILD_TYPE=Release >/dev/null

echo "==> Building sc-runner and sc-table-dump"
cmake --build "$BUILD_DIR" --target sc-runner sc-table-dump -j "$(sysctl -n hw.ncpu 2>/dev/null || nproc)"

# The reference's CMakeLists sends runtime output to reference/bin.
# rm before cp: macOS kills binaries whose signed pages were overwritten
# in place (same inode), so the copies must land on fresh inodes.
BIN_DIR="$TOOL_DIR/reference/bin"
mkdir -p "$TOOL_DIR/bin"
rm -f "$TOOL_DIR/bin/sc-runner" "$TOOL_DIR/bin/sc-table-dump"
cp "$BIN_DIR/sc-runner" "$BIN_DIR/sc-table-dump" "$TOOL_DIR/bin/"
echo "==> Done: $TOOL_DIR/bin/sc-runner, $TOOL_DIR/bin/sc-table-dump"
echo "    game files: $SCP_GAME_FILES"
