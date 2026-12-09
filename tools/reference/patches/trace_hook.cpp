// SPDX-License-Identifier: MIT
// Test-only trace instrumentation for the reference build (see trace_hook.h).
#include "pch.h"
#include "trace_hook.h"

#include "pb.h"
#include "TBall.h"
#include "TBumper.h"
#include "TBlocker.h"
#include "TComponentGroup.h"
#include "TCollisionComponent.h"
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
#include "TTextBoxMessage.h"
#include "TTimer.h"
#include "TTripwire.h"
#include "TWall.h"
#include "TPinballTable.h"

#include <cstdio>
#include <cstring>
#include <vector>

namespace
{
	FILE* OutFile = nullptr;

	// Sound indices played during the current tick (filled by OnSound).
	std::vector<int> TickSounds;

	// Previous-tick component snapshot for the "components" diff.
	struct CompSnap
	{
		std::string type;
		int group = -1;
		std::string name;
		bool registered = false;
		// Generic state
		int mf = 0; // MessageField
		int af = 0; // ActiveFlag
		// TLight
		int on = 0;  // LightOnFlag
		int fl = 0;  // FlasherOnFlag
		int lbi = 0; // LightOnBmpIndex
		// TBumper
		int bbi = 0; // BmpIndex
		// TFlagSpinner
		float sp = 0;  // Speed
		int sd = 0;    // SpinDirection
		int sbi = 0;   // BmpIndex
		// THole
		int bc = 0; // BallCapturedFlag
		int b2 = 0; // BallCapturedSecondStage
		// TKickout
		int kbc = 0; // BallCaputeredFlag (sic, upstream spelling)
		// TKickback
		int ka = 0; // KickActiveFlag
		// TPlunger
		float bo = 0;  // Boost
		int pbf = 0;   // PullbackStartedFlag
		// TLightGroup / TLightBargraph
		int mf2 = 0; // MessageField2 (as int)
	};

	std::vector<CompSnap> PrevSnap;

	// Stable type id: most-derived-first chain of dynamic_casts.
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

	void JsonString(FILE* f, const char* s)
	{
		fputc('"', f);
		for (const char* p = s ? s : ""; *p; p++)
		{
			unsigned char ch = static_cast<unsigned char>(*p);
			switch (ch)
			{
			case '"': fputs("\\\"", f);
				break;
			case '\\': fputs("\\\\", f);
				break;
			case '\n': fputs("\\n", f);
				break;
			case '\r': fputs("\\r", f);
				break;
			case '\t': fputs("\\t", f);
				break;
			default:
				if (ch < 0x20)
					fprintf(f, "\\u%04x", ch);
				else
					fputc(ch, f);
			}
		}
		fputc('"', f);
	}

	// Floats as decimal text with 9 significant digits: exact round-trip for f32,
	// deterministic across runs/platforms for identical bit patterns.
	// Uses a rotating buffer set so several FmtFloat calls can share one fprintf.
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

	CompSnap Snapshot(TPinballComponent* c)
	{
		CompSnap s;
		s.type = ComponentTypeId(c);
		s.group = c->GroupIndex;
		s.name = c->GroupName ? c->GroupName : "";
		s.mf = c->MessageField;
		s.af = static_cast<int>(c->ActiveFlag);
		if (auto* b = dynamic_cast<TBumper*>(c)) s.bbi = b->BmpIndex;
		if (auto* l = dynamic_cast<TLight*>(c))
		{
			s.on = l->LightOnFlag ? 1 : 0;
			s.fl = l->FlasherOnFlag ? 1 : 0;
			s.lbi = l->LightOnBmpIndex;
		}
		if (auto* sp = dynamic_cast<TFlagSpinner*>(c))
		{
			s.sp = sp->Speed;
			s.sd = sp->SpinDirection;
			s.sbi = sp->BmpIndex;
		}
		if (auto* h = dynamic_cast<THole*>(c))
		{
			s.bc = h->BallCapturedFlag ? 1 : 0;
			s.b2 = h->BallCapturedSecondStage ? 1 : 0;
		}
		if (auto* k = dynamic_cast<TKickout*>(c)) s.kbc = k->BallCaputeredFlag;
		if (auto* k = dynamic_cast<TKickback*>(c)) s.ka = k->KickActiveFlag;
		if (auto* p = dynamic_cast<TPlunger*>(c))
		{
			s.bo = p->Boost;
			s.pbf = p->PullbackStartedFlag ? 1 : 0;
		}
		if (auto* lg = dynamic_cast<TLightGroup*>(c)) s.mf2 = static_cast<int>(lg->MessageField2);
		return s;
	}

	void WriteRegistryEntry(const CompSnap& s)
	{
		fprintf(OutFile, "{\"type\":");
		JsonString(OutFile, s.type.c_str());
		fprintf(OutFile, ",\"group\":%d,\"name\":", s.group);
		JsonString(OutFile, s.name.c_str());
		fputc('}', OutFile);
	}

	// Emits per-component field diffs. Keys: see TRACE_SCHEMA.md.
	void WriteCompDiff(int index, const CompSnap& prev, const CompSnap& cur, bool isNew)
	{
		bool first = true;
		auto sep = [&first]()
		{
			if (!first) fputc(',', OutFile);
			first = false;
		};

		fprintf(OutFile, "\"%d\":{", index);
		if (isNew)
		{
			fprintf(OutFile, "\"new\":1,\"type\":");
			JsonString(OutFile, cur.type.c_str());
			fprintf(OutFile, ",\"group\":%d,\"name\":", cur.group);
			JsonString(OutFile, cur.name.c_str());
			first = false;
		}
		if (prev.mf != cur.mf)
		{
			sep();
			fprintf(OutFile, "\"mf\":%d", cur.mf);
		}
		if (prev.af != cur.af)
		{
			sep();
			fprintf(OutFile, "\"af\":%d", cur.af);
		}
		if (prev.on != cur.on)
		{
			sep();
			fprintf(OutFile, "\"on\":%d", cur.on);
		}
		if (prev.fl != cur.fl)
		{
			sep();
			fprintf(OutFile, "\"fl\":%d", cur.fl);
		}
		if (prev.lbi != cur.lbi)
		{
			sep();
			fprintf(OutFile, "\"lbi\":%d", cur.lbi);
		}
		if (prev.bbi != cur.bbi)
		{
			sep();
			fprintf(OutFile, "\"bbi\":%d", cur.bbi);
		}
		if (prev.sp != cur.sp)
		{
			sep();
			fprintf(OutFile, "\"sp\":%s", FmtFloat(cur.sp));
		}
		if (prev.sd != cur.sd)
		{
			sep();
			fprintf(OutFile, "\"sd\":%d", cur.sd);
		}
		if (prev.sbi != cur.sbi)
		{
			sep();
			fprintf(OutFile, "\"sbi\":%d", cur.sbi);
		}
		if (prev.bc != cur.bc)
		{
			sep();
			fprintf(OutFile, "\"bc\":%d", cur.bc);
		}
		if (prev.b2 != cur.b2)
		{
			sep();
			fprintf(OutFile, "\"b2\":%d", cur.b2);
		}
		if (prev.kbc != cur.kbc)
		{
			sep();
			fprintf(OutFile, "\"kbc\":%d", cur.kbc);
		}
		if (prev.ka != cur.ka)
		{
			sep();
			fprintf(OutFile, "\"ka\":%d", cur.ka);
		}
		if (prev.bo != cur.bo)
		{
			sep();
			fprintf(OutFile, "\"bo\":%s", FmtFloat(cur.bo));
		}
		if (prev.pbf != cur.pbf)
		{
			sep();
			fprintf(OutFile, "\"pbf\":%d", cur.pbf);
		}
		if (prev.mf2 != cur.mf2)
		{
			sep();
			fprintf(OutFile, "\"mf2\":%d", cur.mf2);
		}
		fprintf(OutFile, "}");
	}

	const char* TextBoxText(TTextBox* box)
	{
		return box && box->CurrentMessage && box->CurrentMessage->Text ? box->CurrentMessage->Text : "";
	}
}

void trace_hook::Init(const std::string& outPath, const std::string& scenarioName,
                      unsigned long long scenarioHash, float dtMs, unsigned rngSeed)
{
	Close();
	OutFile = fopen(outPath.c_str(), "w");
	if (!OutFile)
	{
		fprintf(stderr, "trace_hook: cannot open %s for writing\n", outPath.c_str());
		return;
	}

	fprintf(OutFile, "{\"t\":\"header\",\"v\":1,\"scenario\":");
	JsonString(OutFile, scenarioName.c_str());
	fprintf(OutFile, ",\"scenario_hash\":\"%016llx\"", scenarioHash);
	fprintf(OutFile, ",\"rng_seed\":%u", rngSeed);
	fprintf(OutFile, ",\"dt_ms\":%s,\"dat\":", FmtFloat(dtMs));
	JsonString(OutFile, pb::DatFileName.c_str());
	fprintf(OutFile, ",\"components\":[");

	if (pb::MainTable)
	{
		PrevSnap.clear();
		PrevSnap.reserve(pb::MainTable->ComponentList.size());
		bool first = true;
		for (auto* comp : pb::MainTable->ComponentList)
		{
			if (!first) fputc(',', OutFile);
			first = false;
			WriteRegistryEntry(Snapshot(comp));
			PrevSnap.push_back(Snapshot(comp));
			PrevSnap.back().registered = true;
		}
	}
	fprintf(OutFile, "]}\n");
}

void trace_hook::OnSound(int soundIndex)
{
	if (OutFile && soundIndex > 0)
		TickSounds.push_back(soundIndex);
}

void trace_hook::DumpTick(int tickNumber, float dtMs)
{
	if (!OutFile)
		return;
	auto* table = pb::MainTable;
	if (!table)
		return;

	fprintf(OutFile, "{\"t\":\"tick\",\"n\":%d,\"dt_ms\":%s,\"tticks\":%d,\"score\":%d,\"ball\":%d,",
	        tickNumber, FmtFloat(dtMs), pb::time_ticks, table->CurScore, table->BallCount);

	// Balls in BallList order.
	fputs("\"balls\":[", OutFile);
	{
		bool first = true;
		for (const auto* ball : table->BallList)
		{
			if (!first) fputc(',', OutFile);
			first = false;
			const int flags = (ball->ActiveFlag ? 1 : 0)
				| (ball->HasGroupFlag ? 2 : 0)
				| (ball->CollisionComp ? 4 : 0);
			fprintf(OutFile,
			        "{\"x\":%s,\"y\":%s,\"z\":%s,\"vx\":%s,\"vy\":%s,\"speed\":%s,\"flags\":%d}",
			        FmtFloat(ball->Position.X), FmtFloat(ball->Position.Y), FmtFloat(ball->Position.Z),
			        FmtFloat(ball->Direction.X * ball->Speed), FmtFloat(ball->Direction.Y * ball->Speed),
			        FmtFloat(ball->Speed), flags);
		}
	}
	fputs("],", OutFile);

	// Flippers in FlipperList order.
	fputs("\"flippers\":[", OutFile);
	{
		bool first = true;
		for (const auto* flipper : table->FlipperList)
		{
			if (!first) fputc(',', OutFile);
			first = false;
			const auto* edge = flipper->FlipperEdge;
			const int state = static_cast<int>(edge->FlipperFlag);
			const float angvel = edge->FlipperFlag == MessageCode::TFlipperNull ? 0.0f : edge->MoveSpeed;
			fprintf(OutFile, "{\"angle\":%s,\"angvel\":%s,\"state\":%d}",
			        FmtFloat(edge->CurrentAngle), FmtFloat(angvel), state);
		}
	}
	fputs("],", OutFile);

	fputs("\"info_msg\":", OutFile);
	JsonString(OutFile, TextBoxText(pb::InfoTextBox));
	fputs(",\"miss_msg\":", OutFile);
	JsonString(OutFile, TextBoxText(pb::MissTextBox));
	fputc(',', OutFile);

	// Sounds played during this tick.
	fputs("\"snd\":[", OutFile);
	{
		bool first = true;
		for (const auto soundIndex : TickSounds)
		{
			if (!first) fputc(',', OutFile);
			first = false;
			fprintf(OutFile, "%d", soundIndex);
		}
	}
	fputs("],", OutFile);

	// Component state diffs.
	fputs("\"components\":{", OutFile);
	{
		auto& comps = table->ComponentList;
		bool first = true;
		auto sep = [&first]()
		{
			if (!first) fputc(',', OutFile);
			first = false;
		};
		const auto prevCount = static_cast<int>(PrevSnap.size());
		const auto curCount = static_cast<int>(comps.size());
		const auto common = prevCount < curCount ? prevCount : curCount;
		for (int i = 0; i < curCount; i++)
		{
			auto cur = Snapshot(comps[i]);
			if (i >= common)
			{
				// Component created mid-run: register inline and treat all fields as changed.
				CompSnap empty{};
				sep();
				WriteCompDiff(i, empty, cur, true);
			}
			else
			{
				const auto& prev = PrevSnap[i];
				bool changed = prev.mf != cur.mf || prev.af != cur.af || prev.on != cur.on || prev.fl != cur.fl
					|| prev.lbi != cur.lbi || prev.bbi != cur.bbi || prev.sp != cur.sp || prev.sd != cur.sd
					|| prev.sbi != cur.sbi || prev.bc != cur.bc || prev.b2 != cur.b2 || prev.kbc != cur.kbc
					|| prev.ka != cur.ka || prev.bo != cur.bo || prev.pbf != cur.pbf || prev.mf2 != cur.mf2
					|| prev.group != cur.group
					|| prev.name != cur.name;
				if (changed)
				{
					sep();
					WriteCompDiff(i, prev, cur, false);
				}
			}
			PrevSnap.resize(i + 1);
			PrevSnap[i] = std::move(cur);
			PrevSnap[i].registered = true;
		}
	}
	fputs("}}\n", OutFile);

	TickSounds.clear();
}

void trace_hook::Close()
{
	if (OutFile)
	{
		fclose(OutFile);
		OutFile = nullptr;
	}
	TickSounds.clear();
	PrevSnap.clear();
}
