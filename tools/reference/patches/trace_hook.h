// SPDX-License-Identifier: MIT
// Test-only trace instrumentation for the reference build.
// Copied into the reference tree by tools/reference/patches/apply.py and
// compiled into the scenario-runner / table-dump tooling only. Observes game
// state; never modifies simulation behavior.
#pragma once
#include <string>

class trace_hook
{
public:
	// Opens the JSON Lines output file and writes the header line
	// (including the component registry). Must be called after pb::init()
	// (needs pb::MainTable) and before the first DumpTick.
	// scenarioHash: FNV-1a 64 of the scenario file bytes, so an edited
	// scenario can't silently orphan a golden trace recorded from it.
	// rngSeed: the seed the runner passed to test_rand::Seed before game
	// setup (default 1); recorded in the header as "rng_seed".
	static void Init(const std::string& outPath, const std::string& scenarioName,
	                 unsigned long long scenarioHash, float dtMs, unsigned rngSeed);

	// Records a game sound for the current tick. Called from loader::play_sound
	// via the patch installed by apply.py.
	static void OnSound(int soundIndex);

	// Dumps the state after tick `tickNumber` as one JSON line
	// (see tools/reference/TRACE_SCHEMA.md).
	static void DumpTick(int tickNumber, float dtMs);

	static void Close();
};
