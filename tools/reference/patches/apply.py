#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Applies the test-only instrumentation patches to the reference checkout.

Idempotent: verifies markers before editing, never modifies gameplay code.
Applied exclusively by tools/reference/build.sh.
"""
import shutil
import sys
from pathlib import Path

PATCH_DIR = Path(__file__).resolve().parent
REF = PATCH_DIR.parent / "reference"
SRC = REF / "SpaceCadetPinball"

LOADER_ANCHOR = """\
#include "Sound.h"
#include "zdrv.h\""""
LOADER_PATCHED = """\
#include "Sound.h"
#include "zdrv.h"
// BEGIN trace hook (test-only instrumentation, tools/reference/patches)
#include "trace_hook.h"
// END trace hook"""

LOADER_CALL_ANCHOR = """\
\tif (soundIndex <= 0)
\t\treturn 0.0;
\tSound::PlaySound(sound_list[soundIndex].WavePtr, pb::time_ticks, soundSource, info);"""
LOADER_CALL_PATCHED = """\
\tif (soundIndex <= 0)
\t\treturn 0.0;
\t// BEGIN trace hook (test-only instrumentation, tools/reference/patches)
\ttrace_hook::OnSound(soundIndex);
\t// END trace hook
\tSound::PlaySound(sound_list[soundIndex].WavePtr, pb::time_ticks, soundSource, info);"""

CMAKE_ANCHOR = "add_executable(SpaceCadetPinball ${SOURCE_FILES})"
CMAKE_PATCHED = """\
add_executable(SpaceCadetPinball ${SOURCE_FILES} SpaceCadetPinball/trace_hook.cpp)

# BEGIN test-only tooling (tools/reference/patches, applied by build.sh).
# The scenario runner and table-dump tool share all game sources but replace
# the game's main(). The game target also links trace_hook.cpp so the patched
# loader.cpp (which calls trace_hook::OnSound) still builds; the hook is inert
# there — every entry point no-ops unless trace_hook::Init opens the output
# file, and the game's main() never calls it. Nothing here changes the game
# target's behavior.
list(REMOVE_ITEM SOURCE_FILES SpaceCadetPinball/SpaceCadetPinball.cpp)
add_executable(sc-runner ${SOURCE_FILES} SpaceCadetPinball/scenario_runner.cpp SpaceCadetPinball/trace_hook.cpp)
add_executable(sc-table-dump ${SOURCE_FILES} SpaceCadetPinball/table_dump.cpp SpaceCadetPinball/trace_hook.cpp)
target_link_libraries(sc-runner ${SDL2_LIBRARY} ${SDL2_MIXER_LIBRARY})
target_link_libraries(sc-table-dump ${SDL2_LIBRARY} ${SDL2_MIXER_LIBRARY})
if(APPLE)
	# The reference targets both arm64 and x86_64 on Apple; the locally installed
	# SDL libraries are arm64-only, so every target builds for arm64 only (the
	# x86_64 slice cannot link — undefined SDL symbols).
	set_target_properties(SpaceCadetPinball sc-runner sc-table-dump PROPERTIES OSX_ARCHITECTURES arm64)
endif()
# END test-only tooling"""

COPIED_FILES = ["trace_hook.h", "trace_hook.cpp", "scenario_runner.cpp", "table_dump.cpp"]


def patch_text(path: Path, anchor: str, patched: str, label: str) -> None:
    text = path.read_text()
    if patched in text:
        print(f"  {label}: already applied")
        return
    if anchor not in text:
        sys.exit(f"ERROR: anchor for {label} not found in {path} — reference version changed?")
    path.write_text(text.replace(anchor, patched, 1))
    print(f"  {label}: applied")


def main() -> None:
    if not SRC.is_dir():
        sys.exit(f"ERROR: reference checkout missing at {REF} — run tools/reference/fetch.sh first")

    for name in COPIED_FILES:
        shutil.copyfile(PATCH_DIR / name, SRC / name)
    print(f"  copied {len(COPIED_FILES)} test-only sources into SpaceCadetPinball/")

    patch_text(SRC / "loader.cpp", LOADER_ANCHOR, LOADER_PATCHED, "loader.cpp include")
    patch_text(SRC / "loader.cpp", LOADER_CALL_ANCHOR, LOADER_CALL_PATCHED, "loader.cpp sound hook")
    patch_text(REF / "CMakeLists.txt", CMAKE_ANCHOR, CMAKE_PATCHED, "CMakeLists.txt tool targets")
    print("patches applied.")


if __name__ == "__main__":
    main()
