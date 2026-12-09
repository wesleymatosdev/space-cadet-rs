// SPDX-License-Identifier: MIT
// Test-only table-graph dump tool for the reference build (see tools/reference/README.md).
// Parses PINBALL.DAT via the reference's own partman/loader and dumps the parsed
// DAT groups, sound list, built table components, collision edges, sprite
// bindings and z-order maps to stable, deterministic JSON. The Rust DAT loader
// must produce an identical dump.
#include "pch.h"

#include "fullscrn.h"
#include "gdrv.h"
#include "GroupData.h"
#include "TPinballTable.h"
#include "loader.h"
#include "midi.h"
#include "options.h"
#include "pb.h"
#include "Sound.h"
#include "TBall.h"
#include "TBlocker.h"
#include "TBumper.h"
#include "TCircle.h"
#include "TComponentGroup.h"
#include "TDrain.h"
#include "TDemo.h"
#include "TFlagSpinner.h"
#include "TFlipper.h"
#include "TFlipperEdge.h"
#include "TGate.h"
#include "THole.h"
#include "TKickback.h"
#include "TKickout.h"
#include "TLight.h"
#include "TLightBargraph.h"
#include "TLightGroup.h"
#include "TLightRollover.h"
#include "TLine.h"
#include "TOneway.h"
#include "TPopupTarget.h"
#include "TPlunger.h"
#include "TRamp.h"
#include "TRollover.h"
#include "TSink.h"
#include "TSoloTarget.h"
#include "TSound.h"
#include "TTableLayer.h"
#include "TTextBox.h"
#include "TTimer.h"
#include "TTripwire.h"
#include "TWall.h"
#include "winmain.h"
#include "zdrv.h"

#include <cmath>
#include <cstdio>
#include <cstring>
#include <map>
#include <string>
#include <vector>

#ifndef SCP_GAME_FILES_DIR
#define SCP_GAME_FILES_DIR "game_files/game_resources"
#endif

namespace
{
	FILE* OutFile = nullptr;

	// Rotating buffers so several FmtFloat calls can share one fprintf call.
	const char* FmtFloat(float v)
	{
		constexpr unsigned BufCount = 16;
		static char bufs[BufCount][32];
		static unsigned next = 0;
		char* buf = bufs[next];
		next = (next + 1) % BufCount;
		snprintf(buf, 32, "%.9g", static_cast<double>(v));
		return buf;
	}

	void JsonString(const char* s)
	{
		fputc('"', OutFile);
		for (const char* p = s ? s : ""; *p; p++)
		{
			const auto ch = static_cast<unsigned char>(*p);
			switch (ch)
			{
			case '"': fputs("\\\"", OutFile);
				break;
			case '\\': fputs("\\\\", OutFile);
				break;
			case '\n': fputs("\\n", OutFile);
				break;
			case '\r': fputs("\\r", OutFile);
				break;
			case '\t': fputs("\\t", OutFile);
				break;
			default:
				if (ch < 0x20)
					fprintf(OutFile, "\\u%04x", ch);
				else
					fputc(ch, OutFile);
			}
		}
		fputc('"', OutFile);
	}

	uint64_t Fnv1a(const void* data, size_t len)
	{
		auto bytes = static_cast<const unsigned char*>(data);
		uint64_t hash = 0xcbf29ce484222325ULL;
		for (size_t i = 0; i < len; i++)
		{
			hash ^= bytes[i];
			hash *= 0x100000001b3ULL;
		}
		return hash;
	}

	const char* ComponentTypeId(TPinballComponent* c)
	{
		if (dynamic_cast<TBall*>(c)) return "TBall";
		if (dynamic_cast<TFlipper*>(c)) return "TFlipper";
		if (dynamic_cast<TPlunger*>(c)) return "TPlunger";
		if (dynamic_cast<TDrain*>(c)) return "TDrain";
		if (dynamic_cast<TDemo*>(c)) return "TDemo";
		if (dynamic_cast<TFlagSpinner*>(c)) return "TFlagSpinner";
		if (dynamic_cast<TGate*>(c)) return "TGate";
		if (dynamic_cast<THole*>(c)) return "THole";
		if (dynamic_cast<TKickback*>(c)) return "TKickback";
		if (dynamic_cast<TKickout*>(c)) return "TKickout";
		if (dynamic_cast<TBumper*>(c)) return "TBumper";
		if (dynamic_cast<TBlocker*>(c)) return "TBlocker";
		if (dynamic_cast<TSink*>(c)) return "TSink";
		if (dynamic_cast<TOneway*>(c)) return "TOneway";
		if (dynamic_cast<TSoloTarget*>(c)) return "TSoloTarget";
		if (dynamic_cast<TPopupTarget*>(c)) return "TPopupTarget";
		if (dynamic_cast<TTripwire*>(c)) return "TTripwire";
		if (dynamic_cast<TLightRollover*>(c)) return "TLightRollover";
		if (dynamic_cast<TRollover*>(c)) return "TRollover";
		if (dynamic_cast<TWall*>(c)) return "TWall";
		if (dynamic_cast<TRamp*>(c)) return "TRamp";
		if (dynamic_cast<TTableLayer*>(c)) return "TTableLayer";
		if (dynamic_cast<TLightBargraph*>(c)) return "TLightBargraph";
		if (dynamic_cast<TLightGroup*>(c)) return "TLightGroup";
		if (dynamic_cast<TComponentGroup*>(c)) return "TComponentGroup";
		if (dynamic_cast<TLight*>(c)) return "TLight";
		if (dynamic_cast<TTextBox*>(c)) return "TTextBox";
		if (dynamic_cast<TTimer*>(c)) return "TTimer";
		if (dynamic_cast<TSound*>(c)) return "TSound";
		if (dynamic_cast<TPinballTable*>(c)) return "TPinballTable";
		return "TPinballComponent";
	}

	// Deterministic startup: same sequence as the scenario runner, no audio.
	bool SetupGame(const std::string& gameFilesDir)
	{
		SDL_SetMainReady();
		if (SDL_Init(SDL_INIT_TIMER | SDL_INIT_AUDIO | SDL_INIT_VIDEO |
			SDL_INIT_EVENTS | SDL_INIT_JOYSTICK | SDL_INIT_GAMECONTROLLER) < 0)
		{
			fprintf(stderr, "SDL_Init failed: %s\n", SDL_GetError());
			return false;
		}
		SDL_Window* window = SDL_CreateWindow("sc-table-dump", SDL_WINDOWPOS_UNDEFINED, SDL_WINDOWPOS_UNDEFINED,
		                                      800, 556, SDL_WINDOW_HIDDEN);
		winmain::MainWindow = window;
		SDL_Renderer* renderer = SDL_CreateRenderer(window, -1, SDL_RENDERER_SOFTWARE);
		winmain::Renderer = renderer;
		if (!renderer)
		{
			fprintf(stderr, "SDL_CreateRenderer failed: %s\n", SDL_GetError());
			return false;
		}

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
		options::Options.Sounds = false;

		if (pb::init() != 0)
		{
			fprintf(stderr, "pb::init failed (missing or invalid .dat file in %s)\n", dir.c_str());
			return false;
		}
		fullscrn::init();
		return true;
	}

	// --- DAT group dump ----------------------------------------------------

	void DumpShortArray(const int16_t* arr, int count)
	{
		fputc('[', OutFile);
		for (int i = 0; i < count; i++)
			fprintf(OutFile, "%s%d", i ? "," : "", arr[i]);
		fputc(']', OutFile);
	}

	void DumpFloatArray(const float* arr, int count)
	{
		fputc('[', OutFile);
		for (int i = 0; i < count; i++)
			fprintf(OutFile, "%s%s", i ? "," : "", FmtFloat(arr[i]));
		fputc(']', OutFile);
	}

	// Prints bitmap fields inline (no braces) for embedding in an entry object.
	void DumpBitmap8(const gdrv_bitmap8* bmp)
	{
		fprintf(OutFile, "\"width\":%d,\"height\":%d,\"x\":%d,\"y\":%d,\"resolution\":%u,\"stride\":%d,\"indexed_stride\":%d",
		        bmp->Width, bmp->Height, bmp->XPosition, bmp->YPosition, bmp->Resolution, bmp->Stride,
		        bmp->IndexedStride);
		if (bmp->IndexedBmpPtr)
			fprintf(OutFile, ",\"data_hash\":\"%016llx\"",
			        static_cast<unsigned long long>(Fnv1a(bmp->IndexedBmpPtr,
			                                               static_cast<size_t>(bmp->IndexedStride) * bmp->Height)));
		else if (bmp->BmpBufPtr1)
			fprintf(OutFile, ",\"data_hash\":\"%016llx\"",
			        static_cast<unsigned long long>(Fnv1a(bmp->BmpBufPtr1,
			                                               static_cast<size_t>(bmp->Stride) * bmp->Height * 4)));
	}

	// Prints z-map fields inline (no braces) for embedding in an entry object.
	void DumpZMap(const zmap_header_type* zmap)
	{
		fprintf(OutFile, "\"width\":%d,\"height\":%d,\"stride\":%d,\"resolution\":%u,\"data_hash\":\"%016llx\"",
		        zmap->Width, zmap->Height, zmap->Stride, zmap->Resolution,
		        static_cast<unsigned long long>(Fnv1a(zmap->ZPtr1,
		                                               static_cast<size_t>(zmap->Stride) * zmap->Height * 2)));
	}

	void DumpDatGroups()
	{
		auto* dat = pb::record_table;
		fprintf(OutFile, "\"dat\":{\"app_name\":");
		JsonString(dat->AppName.c_str());
		fprintf(OutFile, ",\"description\":");
		JsonString(dat->Description.c_str());
		fprintf(OutFile, ",\"group_count\":%zu,\"groups\":[", dat->Groups.size());

		for (size_t g = 0; g < dat->Groups.size(); g++)
		{
			const auto* group = dat->Groups[g];
			fprintf(OutFile, "%s{\"index\":%zu,\"name\":", g ? "," : "", g);
			JsonString(group->GroupName.c_str());
			fprintf(OutFile, ",\"entries\":[");
			const auto& entries = group->GetEntries();
			for (size_t e = 0; e < entries.size(); e++)
			{
				const auto* entry = entries[e];
				fprintf(OutFile, "%s{\"type\":%d,\"size\":%d", e ? "," : "",
				        static_cast<int>(entry->EntryType), entry->FieldSize);
				switch (entry->EntryType)
				{
				case FieldTypes::ShortValue:
					fprintf(OutFile, ",\"value\":%d", *reinterpret_cast<int16_t*>(entry->Buffer));
					break;
				case FieldTypes::Bitmap8bit:
					fputc(',', OutFile);
					DumpBitmap8(reinterpret_cast<gdrv_bitmap8*>(entry->Buffer));
					break;
				case FieldTypes::Bitmap16bit:
					fputc(',', OutFile);
					DumpZMap(reinterpret_cast<zmap_header_type*>(entry->Buffer));
					break;
				case FieldTypes::GroupName:
				case FieldTypes::String:
					fputs(",\"value\":", OutFile);
					JsonString(entry->Buffer);
					break;
				case FieldTypes::Palette:
					fprintf(OutFile, ",\"data_hash\":\"%016llx\"",
					        static_cast<unsigned long long>(Fnv1a(entry->Buffer, 256 * 4)));
					break;
				case FieldTypes::ShortArray:
				{
					fputs(",\"values\":", OutFile);
					DumpShortArray(reinterpret_cast<int16_t*>(entry->Buffer),
					               entry->FieldSize / static_cast<int>(sizeof(int16_t)));
					break;
				}
				case FieldTypes::FloatArray:
				{
					fputs(",\"values\":", OutFile);
					DumpFloatArray(reinterpret_cast<float*>(entry->Buffer),
					               entry->FieldSize / static_cast<int>(sizeof(float)));
					break;
				}
				default:
					fprintf(OutFile, ",\"data_hash\":\"%016llx\"",
					        static_cast<unsigned long long>(Fnv1a(entry->Buffer,
					                                               entry->FieldSize > 0 ? entry->FieldSize : 0)));
					break;
				}
				fputc('}', OutFile);
			}
			fprintf(OutFile, "]}");
		}
		fputs("]}", OutFile);
	}

	// --- Loaded sound list ---------------------------------------------------

	// Sound list, derived exactly like loader::loadfrom: groups whose first
	// ShortValue entry is 202 are sounds, indexed 1-based in group order.
	void DumpSounds()
	{
		auto* dat = pb::record_table;
		fputs(",\"sounds\":[", OutFile);
		bool first = true;
		int soundIndex = 1;
		for (int groupIndex = 0; groupIndex < static_cast<int>(dat->Groups.size()); ++groupIndex)
		{
			const auto value = reinterpret_cast<int16_t*>(dat->field(groupIndex, FieldTypes::ShortValue));
			if (value && *value == 202)
			{
				fprintf(OutFile, "%s{\"index\":%d,\"group\":%d}", first ? "" : ",", soundIndex, groupIndex);
				first = false;
				soundIndex++;
			}
		}
		fputc(']', OutFile);
	}

	// --- Sprite/z-order bindings (bitmap pointer -> dat group index) ---------

	void BuildMediaIndexMaps(std::map<const void*, int>& bmpMap, std::map<const void*, int>& zMapMap)
	{
		auto* dat = pb::record_table;
		for (size_t g = 0; g < dat->Groups.size(); g++)
		{
			if (const auto* bmp = dat->GetBitmap(static_cast<int>(g)))
				bmpMap.emplace(bmp, static_cast<int>(g));
			if (const auto* zmap = dat->GetZMap(static_cast<int>(g)))
				zMapMap.emplace(zmap, static_cast<int>(g));
		}
	}

	void DumpSprites(const std::map<const void*, int>& bmpMap, const std::map<const void*, int>& zMapMap)
	{
		fputs(",\"sprites\":[", OutFile);
		auto& comps = pb::MainTable->ComponentList;
		bool first = true;
		for (size_t i = 0; i < comps.size(); i++)
		{
			auto* comp = comps[i];
			if (!comp->ListBitmap || comp->ListBitmap->empty())
				continue;
			fprintf(OutFile, "%s{\"comp\":%zu,\"list\":[", first ? "" : ",", i);
			first = false;
			for (size_t s = 0; s < comp->ListBitmap->size(); s++)
			{
				const auto& sprite = (*comp->ListBitmap)[s];
				fprintf(OutFile, "%s{\"bmp\":", s ? "," : "");
				auto bmpIt = bmpMap.find(sprite.Bmp);
				if (bmpIt != bmpMap.end())
					fprintf(OutFile, "%d", bmpIt->second);
				else
					fputs("null", OutFile);
				fprintf(OutFile, ",\"zmap\":");
				auto zMapIt = zMapMap.find(sprite.ZMap);
				if (zMapIt != zMapMap.end())
					fprintf(OutFile, "%d", zMapIt->second);
				else
					fputs("null", OutFile);
				fputc('}', OutFile);
			}
			fputc(']', OutFile);
			// Z-order: the zmaps bound to this component's sprites define its depth order.
			fputs(",\"z_order\":[", OutFile);
			{
				bool zFirst = true;
				for (const auto& sprite : *comp->ListBitmap)
				{
					auto it = zMapMap.find(sprite.ZMap);
					if (it != zMapMap.end())
					{
						fprintf(OutFile, "%s%d", zFirst ? "" : ",", it->second);
						zFirst = false;
					}
				}
			}
			fputc(']', OutFile);
			fputc('}', OutFile);
		}
		fputc(']', OutFile);
	}

	// --- Collision edges -----------------------------------------------------

	void DumpEdges()
	{
		fputs(",\"edges\":[", OutFile);
		bool first = true;
		auto& comps = pb::MainTable->ComponentList;
		for (size_t i = 0; i < comps.size(); i++)
		{
			auto* comp = comps[i];
			if (auto* collComp = dynamic_cast<TCollisionComponent*>(comp))
			{
				for (size_t e = 0; e < collComp->EdgeList.size(); e++)
				{
					auto* edge = collComp->EdgeList[e];
					fprintf(OutFile, "%s{\"comp\":%zu,\"edge\":%zu,\"group\":%u,\"type\":",
					        first ? "" : ",", i, e, edge->CollisionGroup);
					first = false;
					if (auto* line = dynamic_cast<TLine*>(edge))
					{
						fprintf(OutFile,
						        "\"line\",\"x0\":%s,\"y0\":%s,\"x1\":%s,\"y1\":%s,\"min_coord\":%s,\"max_coord\":%s}",
						        FmtFloat(line->X0), FmtFloat(line->Y0), FmtFloat(line->X1), FmtFloat(line->Y1),
						        FmtFloat(line->Line.MinCoord), FmtFloat(line->Line.MaxCoord));
					}
					else if (auto* circle = dynamic_cast<TCircle*>(edge))
					{
						fprintf(OutFile, "\"circle\",\"cx\":%s,\"cy\":%s,\"r\":%s}",
						        FmtFloat(circle->Circle.Center.X), FmtFloat(circle->Circle.Center.Y),
						        FmtFloat(std::sqrt(circle->Circle.RadiusSq)));
					}
					else
					{
						fputs("\"unknown\"}", OutFile);
					}
				}
			}
			if (auto* flipper = dynamic_cast<TFlipper*>(comp))
			{
				const auto* fe = flipper->FlipperEdge;
				fprintf(OutFile,
				        "%s{\"comp\":%zu,\"edge\":0,\"group\":%u,\"type\":\"flipper\","
				        "\"origin_x\":%s,\"origin_y\":%s,\"t1_x\":%s,\"t1_y\":%s,\"t2_x\":%s,\"t2_y\":%s,"
				        "\"angle_max\":%s,\"extend_speed\":%s,\"retract_speed\":%s,\"move_speed\":%s,"
				        "\"collision_mult\":%s,\"elasticity\":%s,\"smoothness\":%s}",
				        first ? "" : ",", i, fe->CollisionGroup,
				        FmtFloat(fe->RotOrigin.X), FmtFloat(fe->RotOrigin.Y),
				        FmtFloat(fe->T1Src.X), FmtFloat(fe->T1Src.Y),
				        FmtFloat(fe->T2Src.X), FmtFloat(fe->T2Src.Y),
				        FmtFloat(fe->AngleMax), FmtFloat(fe->ExtendSpeed), FmtFloat(fe->RetractSpeed),
				        FmtFloat(fe->MoveSpeed),
				        FmtFloat(fe->CollisionMult), FmtFloat(fe->Elasticity), FmtFloat(fe->Smoothness));
				first = false;
			}
		}
		fputc(']', OutFile);
	}

	// --- Components ----------------------------------------------------------

	void DumpComponents()
	{
		fputs(",\"components\":[", OutFile);
		auto& comps = pb::MainTable->ComponentList;
		for (size_t i = 0; i < comps.size(); i++)
		{
			auto* comp = comps[i];
			fprintf(OutFile, "%s{\"index\":%zu,\"type\":", i ? "," : "", i);
			JsonString(ComponentTypeId(comp));
			fprintf(OutFile, ",\"group\":%d,\"name\":", comp->GroupIndex);
			JsonString(comp->GroupName ? comp->GroupName : "");
			fprintf(OutFile, ",\"message_field\":%d,\"active_flag\":%d", comp->MessageField,
			        static_cast<int>(comp->ActiveFlag));
			if (auto* collComp = dynamic_cast<TCollisionComponent*>(comp))
			{
				fprintf(OutFile, ",\"elasticity\":%s,\"smoothness\":%s,\"boost\":%s,\"threshold\":%s",
				        FmtFloat(collComp->Elasticity), FmtFloat(collComp->Smoothness),
				        FmtFloat(collComp->Boost), FmtFloat(collComp->Threshold));
			}
			if (auto* flipper = dynamic_cast<TFlipper*>(comp))
				fprintf(OutFile, ",\"bmp_index\":%d", flipper->BmpIndex);
			fputc('}', OutFile);
		}
		fputc(']', OutFile);
	}

	void DumpTable()
	{
		fprintf(OutFile, ",\"table\":{\"player_count\":%d,\"current_player\":%d,\"ball_count\":%d,\"max_ball_count\":%d",
		        pb::MainTable->PlayerCount, pb::MainTable->CurrentPlayer, pb::MainTable->BallCount,
		        pb::MainTable->MaxBallCount);
		fprintf(OutFile, ",\"plunger_x\":%s,\"plunger_y\":%s,\"gravity_dir_mult\":%s,\"gravity_angle_x\":%s,\"gravity_angle_y\":%s,\"collision_comp_offset\":%s",
		        FmtFloat(pb::MainTable->PlungerPosition.X), FmtFloat(pb::MainTable->PlungerPosition.Y),
		        FmtFloat(pb::MainTable->GravityDirVectMult), FmtFloat(pb::MainTable->GravityAngleX),
		        FmtFloat(pb::MainTable->GravityAnglY), FmtFloat(pb::MainTable->CollisionCompOffset));
		for (auto* comp : pb::MainTable->ComponentList)
		{
			if (auto* layer = dynamic_cast<TTableLayer*>(comp))
			{
				fprintf(OutFile, ",\"table_layer_gravity_mult\":%s,\"gravity_dir_x\":%s,\"gravity_dir_y\":%s",
				        FmtFloat(layer->GraityMult), FmtFloat(layer->GraityDirX), FmtFloat(layer->GraityDirY));
				break;
			}
		}
		fputc('}', OutFile);
	}
}

int main(int argc, char** argv)
{
	const char* outPath = nullptr;
	std::string gameFilesDir = SCP_GAME_FILES_DIR;

	for (int i = 1; i < argc; i++)
	{
		if (strcmp(argv[i], "--out") == 0 && i + 1 < argc)
			outPath = argv[++i];
		else if (strcmp(argv[i], "--game-files") == 0 && i + 1 < argc)
			gameFilesDir = argv[++i];
		else
		{
			fprintf(stderr, "usage: sc-table-dump --out <dump.json> [--game-files <dir>]\n");
			return 1;
		}
	}
	if (!outPath)
	{
		fprintf(stderr, "usage: sc-table-dump --out <dump.json> [--game-files <dir>]\n");
		return 1;
	}

	if (!SetupGame(gameFilesDir))
		return 1;

	OutFile = fopen(outPath, "w");
	if (!OutFile)
	{
		fprintf(stderr, "cannot open %s for writing\n", outPath);
		return 1;
	}

	fprintf(OutFile, "{\"dat_file\":");
	JsonString(pb::DatFileName.c_str());

	// FONT.DAT presence (not parsed by the reference loader; presence only).
	{
		std::string fontPath = gameFilesDir;
		if (!fontPath.empty() && fontPath.back() != '/' && fontPath.back() != '\\')
			fontPath += '/';
		fontPath += "FONT.DAT";
		FILE* fontFile = fopen(fontPath.c_str(), "rb");
		if (fontFile)
		{
		 fseek(fontFile, 0, SEEK_END);
		 fprintf(OutFile, ",\"font_dat\":{\"present\":true,\"size\":%ld}", ftell(fontFile));
		 fclose(fontFile);
		}
		else
		{
			fputs(",\"font_dat\":{\"present\":false}", OutFile);
		}
	}

	fputc(',', OutFile);
	DumpDatGroups();
	DumpSounds();

	std::map<const void*, int> bmpMap, zMapMap;
	BuildMediaIndexMaps(bmpMap, zMapMap);
	DumpSprites(bmpMap, zMapMap);
	DumpEdges();
	DumpComponents();
	DumpTable();

	fputs("}\n", OutFile);
	fclose(OutFile);
	OutFile = nullptr;

	printf("table dump written to %s\n", outPath);
	return 0;
}
