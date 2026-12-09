// SPDX-License-Identifier: MIT
// Test-only scenario runner for the reference build (see tools/reference/README.md).
// Mirrors the winmain init sequence, then runs a fixed-step simulation from a
// declarative scenario JSON and dumps a JSONL trace via trace_hook.
#include "pch.h"

#include "fullscrn.h"
#include "midi.h"
#include "options.h"
#include "pb.h"
#include "render.h"
#include "Sound.h"
#include "trace_hook.h"
#include "winmain.h"

#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

// Default game-data directory (relative to the repo root); override with
// --game-files. build.sh always passes it explicitly.
#ifndef SCP_GAME_FILES_DIR
#define SCP_GAME_FILES_DIR "game_files/game_resources"
#endif

// ---------------------------------------------------------------------------
// Minimal JSON parser (objects, arrays, strings, numbers, booleans, null).
// Only used to read the declarative scenario files from tests/scenarios/.
// ---------------------------------------------------------------------------

namespace minijson
{
	struct Value;

	using Object = std::vector<std::pair<std::string, Value>>;

	struct Value
	{
		enum class Kind { Null, Bool, Number, String, Array, Object } kind = Kind::Null;
		bool boolean = false;
		double number = 0;
		std::string str;
		std::vector<Value> array;
		Object object;

		const Value* find(const char* key) const
		{
			for (const auto& kv : object)
				if (kv.first == key)
					return &kv.second;
			return nullptr;
		}
	};

	struct Parser
	{
		const char* p;
		explicit Parser(const char* text) : p(text) {}

		[[noreturn]] void fail(const char* what)
		{
			fprintf(stderr, "scenario JSON parse error: %s near: %.40s\n", what, p);
			exit(1);
		}

		void skipWs()
		{
			while (*p == ' ' || *p == '\t' || *p == '\n' || *p == '\r') p++;
		}

		char peek()
		{
			skipWs();
			return *p;
		}

		void expect(char c)
		{
			if (peek() != c) fail("expected char");
			p++;
		}

		Value parseValue()
		{
			Value v;
			switch (peek())
			{
			case '{': v.kind = Value::Kind::Object;
				parseObject(v);
				break;
			case '[': v.kind = Value::Kind::Array;
				parseArray(v);
				break;
			case '"': v.kind = Value::Kind::String;
				parseString(v.str);
				break;
			case 't': v.kind = Value::Kind::Bool;
				v.boolean = true;
				if (strncmp(p, "true", 4) != 0) fail("bad literal");
				p += 4;
				break;
			case 'f': v.kind = Value::Kind::Bool;
				v.boolean = false;
				if (strncmp(p, "false", 5) != 0) fail("bad literal");
				p += 5;
				break;
			case 'n': v.kind = Value::Kind::Null;
				if (strncmp(p, "null", 4) != 0) fail("bad literal");
				p += 4;
				break;
			default:
				v.kind = Value::Kind::Number;
				{
					char* end = nullptr;
					v.number = strtod(p, &end);
					if (end == p) fail("bad number");
					p = end;
				}
				break;
			}
			return v;
		}

		void parseObject(Value& v)
		{
			expect('{');
			if (peek() == '}')
			{
				p++;
				return;
			}
			while (true)
			{
				std::string key;
				parseStringRaw(key);
				expect(':');
				v.object.emplace_back(std::move(key), parseValue());
				const char c = peek();
				if (c == ',')
				{
					p++;
					continue;
				}
				if (c == '}')
				{
					p++;
					return;
				}
				fail("expected , or }");
			}
		}

		void parseArray(Value& v)
		{
			expect('[');
			if (peek() == ']')
			{
				p++;
				return;
			}
			while (true)
			{
				v.array.push_back(parseValue());
				const char c = peek();
				if (c == ',')
				{
					p++;
					continue;
				}
				if (c == ']')
				{
					p++;
					return;
				}
				fail("expected , or ]");
			}
		}

		void parseStringRaw(std::string& out)
		{
			skipWs();
			if (*p != '"') fail("expected string");
			p++;
			while (*p && *p != '"')
			{
				if (*p == '\\' && p[1])
				{
					p++;
					switch (*p)
					{
					case 'n': out.push_back('\n');
						break;
					case 't': out.push_back('\t');
						break;
					case 'r': out.push_back('\r');
						break;
					default: out.push_back(*p);
					}
					p++;
				}
				else
				{
					out.push_back(*p++);
				}
			}
			if (*p != '"') fail("unterminated string");
			p++;
		}

		void parseString(std::string& out)
		{
			parseStringRaw(out);
		}
	};
}

// ---------------------------------------------------------------------------
// Scenario execution
// ---------------------------------------------------------------------------

namespace
{
	struct InputEvent
	{
		int tick;
		std::string event;
	};

	struct Scenario
	{
		std::string name;
		float dtMs = 16.666f;
		int ticks = 0;
		// Optional "rng_seed" field; absent = the test RNG default (1). See
		// test_rand.h and TRACE_SCHEMA.md.
		unsigned rngSeed = 1;
		std::vector<InputEvent> inputs;
	};

	// Default keyboard bindings (options.cpp ControlOption defaults).
	struct KeyBinding
	{
		const char* eventName;
		int keyCode;
	};

	const KeyBinding Bindings[] =
	{
		{"left_flipper_down", SDLK_z},
		{"left_flipper_up", SDLK_z},
		{"right_flipper_down", SDLK_SLASH},
		{"right_flipper_up", SDLK_SLASH},
		{"plunger_down", SDLK_SPACE},
		{"plunger_up", SDLK_SPACE},
		{"nudge_left_down", SDLK_x},
		{"nudge_left_up", SDLK_x},
		{"nudge_right_down", SDLK_PERIOD},
		{"nudge_right_up", SDLK_PERIOD},
		{"nudge_up_down", SDLK_UP},
		{"nudge_up_up", SDLK_UP},
	};

	void ApplyEvent(const std::string& event)
	{
		if (event == "plunger_fire")
		{
			pb::launch_ball();
			return;
		}
		for (const auto& binding : Bindings)
		{
			if (event == binding.eventName)
			{
				const GameInput input(InputTypes::Keyboard, binding.keyCode);
				const bool isUp = event.size() > 3 && event.compare(event.size() - 3, 3, "_up") == 0;
				if (isUp)
					pb::InputUp(input);
				else
					pb::InputDown(input);
				return;
			}
		}
		fprintf(stderr, "unknown input event: %s\n", event.c_str());
		exit(1);
	}

	Scenario LoadScenario(const char* path, unsigned long long& scenarioHash)
	{
		FILE* f = fopen(path, "rb");
		if (!f)
		{
			fprintf(stderr, "cannot open scenario file: %s\n", path);
			exit(1);
		}
		std::string text;
		{
			char buf[4096];
			size_t n;
			while ((n = fread(buf, 1, sizeof buf, f)) > 0)
				text.append(buf, n);
		}
		fclose(f);

		// FNV-1a 64 of the exact scenario file bytes; recorded in the trace
		// header so an edited-but-unrenamed scenario can't silently orphan a
		// golden trace recorded from different content.
		scenarioHash = 0xcbf29ce484222325ULL;
		for (unsigned char c : text)
		{
			scenarioHash ^= c;
			scenarioHash *= 0x100000001b3ULL;
		}

		minijson::Parser parser(text.c_str());
		const auto root = parser.parseValue();
		if (root.kind != minijson::Value::Kind::Object)
		{
			fprintf(stderr, "scenario root must be an object\n");
			exit(1);
		}

		Scenario s;
		if (const auto* v = root.find("name"))
			s.name = v->str;
		if (const auto* v = root.find("dt_ms"))
			s.dtMs = static_cast<float>(v->number);
		if (const auto* v = root.find("ticks"))
			s.ticks = static_cast<int>(v->number);
		if (const auto* v = root.find("rng_seed"))
		{
			if (v->kind != minijson::Value::Kind::Number || v->number < 0.0
				|| v->number > 4294967295.0 || v->number != std::floor(v->number))
			{
				fprintf(stderr,
				        "scenario \"%s\": rng_seed must be an integer in [0, 2^32)\n",
				        s.name.c_str());
				exit(1);
			}
			s.rngSeed = static_cast<unsigned>(v->number);
		}
		if (const auto* v = root.find("inputs"))
			for (const auto& ev : v->array)
			{
				const auto* tick = ev.find("tick");
				const auto* event = ev.find("event");
				if (!tick || !event)
				{
					fprintf(stderr, "input entries need \"tick\" and \"event\"\n");
					exit(1);
				}
				s.inputs.push_back({static_cast<int>(tick->number), event->str});
			}

		if (s.ticks <= 0)
		{
			fprintf(stderr, "scenario needs a positive \"ticks\" count\n");
			exit(1);
		}

		// The runner applies inputs in file order at their tick; out-of-order or
		// out-of-range ticks would silently strand events (the cursor only ever
		// moves forward), so reject them loudly instead of recording a trace of
		// the wrong stimulus.
		int previousTick = 0;
		for (const auto& ev : s.inputs)
		{
			if (ev.tick < 1 || ev.tick > s.ticks)
			{
				fprintf(stderr,
				        "scenario \"%s\": input tick %d out of range [1, %d] (event: %s)\n",
				        s.name.c_str(), ev.tick, s.ticks, ev.event.c_str());
				exit(1);
			}
			if (ev.tick < previousTick)
			{
				fprintf(stderr,
				        "scenario \"%s\": inputs must be sorted by non-decreasing tick; "
				        "found %d after %d (event: %s)\n",
				        s.name.c_str(), ev.tick, previousTick, ev.event.c_str());
				exit(1);
			}
			previousTick = ev.tick;
		}
		return s;
	}

	// Same startup sequence as winmain::WinMain, without audio output.
	bool SetupGame(const std::string& gameFilesDir)
	{
		SDL_SetMainReady();
		if (SDL_Init(SDL_INIT_TIMER | SDL_INIT_AUDIO | SDL_INIT_VIDEO |
			SDL_INIT_EVENTS | SDL_INIT_JOYSTICK | SDL_INIT_GAMECONTROLLER) < 0)
		{
			fprintf(stderr, "SDL_Init failed: %s\n", SDL_GetError());
			return false;
		}

		// Hidden window + software renderer: enough for fullscrn/render bookkeeping.
		SDL_Window* window = SDL_CreateWindow("sc-runner", SDL_WINDOWPOS_UNDEFINED, SDL_WINDOWPOS_UNDEFINED,
		                                      800, 556, SDL_WINDOW_HIDDEN);
		winmain::MainWindow = window;
		if (!window)
		{
			fprintf(stderr, "SDL_CreateWindow failed: %s\n", SDL_GetError());
			return false;
		}
		SDL_Renderer* renderer = SDL_CreateRenderer(window, -1, SDL_RENDERER_SOFTWARE);
		winmain::Renderer = renderer;
		if (!renderer)
		{
			fprintf(stderr, "SDL_CreateRenderer failed: %s\n", SDL_GetError());
			return false;
		}

		// ImGui context (options + PostProcessOptions need it). Empty ini file name
		// keeps option loading deterministic: pure built-in defaults, no user file.
		IMGUI_CHECKVERSION();
		ImGui::CreateContext();
		ImGuiIO& io = ImGui::GetIO();
		winmain::ImIO = &io;
		io.IniFilename = "";

		options::InitPrimary();

		std::string dir = gameFilesDir;
		if (!dir.empty() && dir.back() != '/' && dir.back() != '\\')
			dir += '/';
		std::vector<const char*> searchPaths{dir.c_str()};
		pb::SelectDatFile(searchPaths);

		Sound::Init(false, options::Options.SoundChannels, options::Options.Sounds,
		            options::Options.SoundVolume);
		if (!midi::music_init(false, options::Options.MusicVolume))
			options::Options.Music = false;
		// Mirror winmain: without an opened audio device, sounds are off.
		options::Options.Sounds = false;

		if (pb::init() != 0)
		{
			fprintf(stderr, "pb::init failed (missing or invalid .dat file in %s)\n", dir.c_str());
			return false;
		}

		fullscrn::init();
		pb::reset_table();
		pb::firsttime_setup();
		return true;
	}
}

int main(int argc, char** argv)
{
	const char* scenarioPath = nullptr;
	const char* outPath = nullptr;
	std::string gameFilesDir = SCP_GAME_FILES_DIR;

	for (int i = 1; i < argc; i++)
	{
		if (strcmp(argv[i], "--scenario") == 0 && i + 1 < argc)
			scenarioPath = argv[++i];
		else if (strcmp(argv[i], "--out") == 0 && i + 1 < argc)
			outPath = argv[++i];
		else if (strcmp(argv[i], "--game-files") == 0 && i + 1 < argc)
			gameFilesDir = argv[++i];
		else
		{
			fprintf(stderr,
			        "usage: sc-runner --scenario <file.json> --out <trace.jsonl> [--game-files <dir>]\n");
			return 1;
		}
	}
	if (!scenarioPath || !outPath)
	{
		fprintf(stderr, "usage: sc-runner --scenario <file.json> --out <trace.jsonl> [--game-files <dir>]\n");
		return 1;
	}

	unsigned long long scenarioHash = 0;
	const Scenario scenario = LoadScenario(scenarioPath, scenarioHash);

	// Seed the test RNG before any game setup: gameplay consumes it from the
	// first simulated frame (and seeding here keeps the sequence independent
	// of anything SDL/loader do first). Default seed is 1 when the scenario
	// has no "rng_seed" field (test_rand.h).
	test_rand::Seed(scenario.rngSeed);

	if (!SetupGame(gameFilesDir))
		return 1;

	// Start a new 1-player game (same as the real shell on launch).
	pb::replay_level(false);

	trace_hook::Init(outPath, scenario.name, scenarioHash, scenario.dtMs, scenario.rngSeed);

	// Fixed-step loop: apply scripted inputs, step one frame, dump one tick.
	size_t inputIndex = 0;
	for (int tick = 1; tick <= scenario.ticks; tick++)
	{
		while (inputIndex < scenario.inputs.size() && scenario.inputs[inputIndex].tick == tick)
		{
			ApplyEvent(scenario.inputs[inputIndex].event);
			inputIndex++;
		}
		pb::frame(scenario.dtMs);
		trace_hook::DumpTick(tick, scenario.dtMs);
	}

	trace_hook::Close();

	// Skip pb::uninit(): it writes the high-score file, which a test run must not
	// do. The process exits here; SDL teardown is unnecessary for a CLI tool.
	printf("scenario %s: %d ticks -> %s\n", scenario.name.c_str(), scenario.ticks, outPath);
	return 0;
}
