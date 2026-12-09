#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Applies the test-only instrumentation patches to the reference checkout.

Idempotent: every step detects any previous application by its patch marker
and skips; a tree patched by a different (older) apply.py version is rejected
loudly instead of being patched a second time. Applied exclusively by
tools/reference/build.sh.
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
// BEGIN trace hook include (test-only instrumentation, tools/reference/patches)
#include "trace_hook.h"
// END trace hook include"""
LOADER_INCLUDE_MARKER = "// BEGIN trace hook include"

LOADER_CALL_ANCHOR = """\
\tif (soundIndex <= 0)
\t\treturn 0.0;
\tSound::PlaySound(sound_list[soundIndex].WavePtr, pb::time_ticks, soundSource, info);"""
LOADER_CALL_PATCHED = """\
\tif (soundIndex <= 0)
\t\treturn 0.0;
\t// BEGIN trace hook sound (test-only instrumentation, tools/reference/patches)
\ttrace_hook::OnSound(soundIndex);
\t// END trace hook sound
\tSound::PlaySound(sound_list[soundIndex].WavePtr, pb::time_ticks, soundSource, info);"""
LOADER_CALL_MARKER = "// BEGIN trace hook sound"

# Fixed-seed, machine-independent test RNG: RandFloat() in pch.h is the single
# funnel through which TBall, TPlunger, TTableLayer, TDemo, pb and TLightGroup
# consume host libc rand(); routing it through test_rand removes the host-libc
# dependency from every RandFloat() consumer in one edit.
PCH_ANCHOR = """\
inline float RandFloat()
{
\treturn static_cast<float>(std::rand() / static_cast<double>(RAND_MAX));
}"""
PCH_PATCHED = """\
// BEGIN test RNG (test-only instrumentation, tools/reference/patches)
#include "test_rand.h"
// END test RNG
inline float RandFloat()
{
\t// BEGIN test RNG body (test-only instrumentation, tools/reference/patches)
\treturn static_cast<float>(test_rand::Rand() / static_cast<double>(test_rand::kRandMax));
\t// END test RNG body
}"""

# TLightGroup.cpp also calls raw rand() directly (4 sites); each is replaced
# 1:1 with test_rand::Rand(), preserving the original call shape (rand()%N).
TLIGHTGROUP_REPLACEMENTS = [
    ("if (rand() % 100 > 70)",
     "if (test_rand::Rand() % 100 > 70)"),
    ("static_cast<float>(rand() % 100 > 70)",
     "static_cast<float>(test_rand::Rand() % 100 > 70)"),
    ("auto randModCount = rand() % noBmpInd1Count;",
     "auto randModCount = test_rand::Rand() % noBmpInd1Count;"),
    ("auto randModCount = rand() % bmpInd1Count;",
     "auto randModCount = test_rand::Rand() % bmpInd1Count;"),
]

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
\t# The reference targets both arm64 and x86_64 on Apple; the locally installed
\t# SDL libraries are arm64-only, so every target builds for arm64 only (the
\t# x86_64 slice cannot link — undefined SDL symbols).
\tset_target_properties(SpaceCadetPinball sc-runner sc-table-dump PROPERTIES OSX_ARCHITECTURES arm64)
endif()
# END test-only tooling"""
CMAKE_MARKER = "# BEGIN test-only tooling"

COPIED_FILES = ["trace_hook.h", "trace_hook.cpp", "scenario_runner.cpp",
                "table_dump.cpp", "test_rand.h"]


def patch_text(path: Path, anchor: str, patched: str, label: str, marker: str) -> None:
    text = path.read_text()
    if patched in text:
        print(f"  {label}: already applied")
        return
    if marker in text:
        sys.exit(
            f"ERROR: {label}: {path} already carries a patch marker "
            f"({marker.strip()!r}) but not the current patch content — the tree "
            f"was patched by a different (older) apply.py version. Re-run "
            f"tools/reference/fetch.sh for a fresh checkout, then build.sh."
        )
    if anchor not in text:
        sys.exit(
            f"ERROR: anchor for {label} not found in {path} — reference version "
            f"changed, or the tree carries instrumentation from another apply.py "
            f"version (re-run tools/reference/fetch.sh for a fresh checkout)."
        )
    path.write_text(text.replace(anchor, patched, 1))
    print(f"  {label}: applied")


def replace_once(path: Path, old: str, new: str, label: str) -> None:
    """1:1 rewrite of a unique code pattern; safe to re-run."""
    text = path.read_text()
    if new in text:
        print(f"  {label}: already applied")
        return
    if old not in text:
        sys.exit(f"ERROR: pattern for {label} not found in {path} — reference version changed?")
    path.write_text(text.replace(old, new, 1))
    print(f"  {label}: applied")


def main() -> None:
    if not SRC.is_dir():
        sys.exit(f"ERROR: reference checkout missing at {REF} — run tools/reference/fetch.sh first")

    for name in COPIED_FILES:
        shutil.copyfile(PATCH_DIR / name, SRC / name)
    print(f"  copied {len(COPIED_FILES)} test-only sources into SpaceCadetPinball/")

    patch_text(SRC / "loader.cpp", LOADER_ANCHOR, LOADER_PATCHED,
               "loader.cpp include", LOADER_INCLUDE_MARKER)
    patch_text(SRC / "loader.cpp", LOADER_CALL_ANCHOR, LOADER_CALL_PATCHED,
               "loader.cpp sound hook", LOADER_CALL_MARKER)
    patch_text(SRC / "pch.h", PCH_ANCHOR, PCH_PATCHED,
               "pch.h test RNG", "// BEGIN test RNG")
    for old, new in TLIGHTGROUP_REPLACEMENTS:
        replace_once(SRC / "TLightGroup.cpp", old, new, "TLightGroup.cpp rand() site")
    patch_text(REF / "CMakeLists.txt", CMAKE_ANCHOR, CMAKE_PATCHED,
               "CMakeLists.txt tool targets", CMAKE_MARKER)
    print("patches applied.")


if __name__ == "__main__":
    main()
