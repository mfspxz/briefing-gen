# briefing — on-demand Lucidota daily briefing podcast generator

Work order WO-PODCAST (lens A #3, Karpathy "How I use LLMs": the NotebookLM
pattern — sources in, deep-dive podcast out). We own the podcast skill and
generate almost nothing with it; this is the cheapest exocortex upgrade
available for Zack's pedicab hours.

## Single command

```sh
~/workspace/bin/briefing
```

That's it. It reads today's ledger, builds the script, synthesizes, and drops
the MP3 at `~/workspace/briefings/2026-10-10.mp3` (date-stamped).

## Options

```sh
briefing [--date YYYY-MM-DD] [--out PATH] [--top N] [--dry-run] [--script-out PATH]
```

| flag | meaning |
|---|---|
| `--date` | briefing date, default today (America/Vancouver) |
| `--out` | MP3 destination, default `~/workspace/briefings/<date>.mp3` |
| `--top` | max ledger highlights, default 18 |
| `--dry-run` | print the script, skip synthesis (fast iteration) |
| `--script-out PATH` | write the script file only, skip synthesis |

## How it works

1. **Ledger scan** — reads `~/ledger/ledger-*.jsonl`, takes entries whose UTC
   timestamp falls on the target America/Vancouver day.
2. **Highlight extraction** — entries with a `summary` become highlights;
   entries with `event` + `note`/`notable`/`detail` get a derived headline;
   pure machine events (no human text) are aggregated per actor ("N cycle
   complete events fired today") instead of read out one by one.
3. **Ranking** — proven/fixed verdicts, decisions/incidents/audits, Zack's own
   directives (always first), and COMPLETE/VERDICT/PIVOT/SHIP keywords score
   up; machine chatter scores down. Near-duplicates collapse (status verbs
   like start/done are stripped from the dedupe key).
4. **Track completions** — latest cycle verdict per dogfood track parsed from
   `~/workspace/dogfood/track-*/SCOREBOARD.md` ("Track A connect-google:
   cycle 11 on inbox-zero-loop came back disproven…").
5. **Spoken-form script** — two-host dialogue (see Cast), run through a
   spoken-form normalizer: numbers → words ("three million…"), dates →
   "October tenth, twenty twenty-six", versions ("v3.11.1" → "vee three
   eleven one"), hashes/shas/uuids → "a hash", acronyms → spelled letters,
   `$5` → "five dollars", `10%` → "ten percent", `10/20` → "ten of twenty",
   markdown/URLs/JSON blobs stripped. ~130 wpm; the script targets 10–15 min.
6. **Synthesis** — `podcast-helper generate` with `--series-id
   lucidota-briefing` (stable cover art across episodes), topics file for
   future dedup. The MP3 is header-verified (ID3/frame-sync + size sanity)
   and copied to the stable `~/workspace/briefings/<date>.mp3` path.

Exit non-zero with a message on any failure (no ledger data, helper failure,
blocked content, bad MP3). Never produces a partial episode.

## Cast (series-pinned)

| Host | Voice | Notes |
|---|---|---|
| Alex | `avocado_v2:MAI_03` (Smooth) | opens, alternate tee-ups |
| Jordan | `avocado_v2:MAI_01` (Warm) | co-host |

Same hosts and voices every episode, per the podcast skill's recurring-series
rule. **Parent agent: record this pairing in `~/MEMORY.md`** ("podcast host
Alex = avocado_v2:MAI_03", "podcast host Jordan = avocado_v2:MAI_01") — this
subagent cannot edit memory files.

## ZACK-DECISION — scheduling

**No cron job was created, and none should be created by an agent on its own
authority.** This is deliberate, per standing doctrine:

- **META-BURN KILL** (2026-10-08): report-generator crons
  (tentacle-daily-content, tentacle-nightly-digest, corpus-nightly-diff) were
  permanently removed. This generator is exactly that class of thing — a
  report generator. It ships as an on-demand tool, not a scheduled job.
- **No-timers doctrine**: autonomous loops are event-driven, never
  timer-driven.

Whether this runs daily, before his pedicab shifts, or never, is **Zack's
call** — that's what ZACK-DECISION means here. If he wants it recurring, the
sanctioned shape is an event-driven trigger (e.g. a hook on ledger
day-rollover or an explicit "brief me" order), not a timer cron. An agent
wiring a daily cron for this without his explicit say-so would be a doctrine
violation — the same class as failures #18/#23/#24.

## Build notes

- Rust binary (`cargo build --release`), zero Python. `cargo test` — 12 unit
  tests (spoken-form normalizer, dedupe, script structure).
- No secrets anywhere: reads the public ledger and scoreboards; synthesis
  goes through the existing `podcast-helper` toolchain.
- No destructive git ops. This repo: `~/workspace/briefing-gen` (own git
  repo; `~/workspace` itself is not one).
- Completion is ledgered via `~/ledger/ledger.py` like everything else.
