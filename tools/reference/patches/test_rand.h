// SPDX-License-Identifier: MIT
// Test-only deterministic replacement for the host libc rand().
//
// Golden traces must be reproducible on every machine, but the reference
// consumes host libc rand() in gameplay paths (TBall::throw_ball,
// TPlunger::Collision, TTableLayer::FieldEffect, TLightGroup animations —
// routed through RandFloat() in pch.h). This header provides a fixed-seed,
// machine-independent generator that apply.py wires in at those call sites.
// The stock reference sources keep std::rand(); this is instrumentation
// applied exclusively by tools/reference/build.sh.
//
// Algorithm (this exact definition is the contract with the Rust port and
// tools/reference/TRACE_SCHEMA.md — do not change constants or masking):
//
//   state: unsigned 32-bit, seeded with `seed` (default 1)
//   step:  state = state * 1103515245 + 12345   (mod 2^32)
//   Rand() returns (state >> 16) & 0x7fff
//
// i.e. the "standard suggested" minimal-standard generator from the C
// standard (classic ANSI LCG, K&R style). All arithmetic is unsigned 32-bit
// (unsigned int is exactly 32-bit on every platform we build for; the
// multiplication is allowed to wrap). The output range is [0, 32767],
// mirroring the classic rand()/RAND_MAX shape.
#pragma once

namespace test_rand
{
	// Max value returned by Rand(), playing the role of RAND_MAX for the
	// classic 15-bit generator (named kRandMax to avoid the RAND_MAX macro).
	constexpr int kRandMax = 32767;

	// The mutable state lives in a function-local static (not an inline
	// variable) so the header compiles cleanly pre-C++17, which the
	// reference tree does.
	inline unsigned int& State()
	{
		static unsigned int state = 1;
		return state;
	}

	inline void Seed(unsigned int seed)
	{
		State() = seed;
	}

	inline int Rand()
	{
		unsigned int& state = State();
		state = state * 1103515245u + 12345u;
		return static_cast<int>((state >> 16) & 0x7fffu);
	}
}
