# Semantic Edit

Natural-language photo transforms for Goghle, backed by the same cloud image
models already available to the user via **Codex (ChatGPT)**, **Antigravity
(Gemini)**, and (later) **Grok / xAI Imagine**. Classic local recipes remain
the offline path; Semantic Edit is an explicit, opt-in cloud path.

## Goals

- Individual and bulk workflows that share one prompt dialog.
- App-managed **variants** only — never write beside or over watched originals.
- Provider choice defaults to **last used**; unavailable providers are
  **greyed out** (disabled), not auto-substituted.
- Semantic input **defaults to the current look** (original + classic
  `EditRecipe` applied), with an optional “from original” toggle.
- Stay consistent with Goghle’s privacy story: cloud only when the user
  deliberately runs Semantic Edit.

## Non-goals (v1)

- On-device diffusion / fully offline generative models.
- Painting masks or region-only edits.
- Auto-scanning the library or background uploads.
- Replacing the main library tile with an AI result by default.
- Cross-provider automatic failover when quota is exhausted.

---

## Key Decisions

| Decision | Choice | Rationale |
|---|---|---|
| Where Kept results live | **App-managed variants** under Goghle data dir | Keeps originals pure; matches “referenced library” model; easy discard |
| Default provider | **Last used** (persisted in settings) | Low friction after first choice |
| Classic recipe before AI | **On by default** | Respects work already done in the edit strip |
| Unavailable provider UX | **Grey out** options | Honest about auth/quota; user picks another consciously |
| Originals | Never mutated | Hard product rule |
| Network | Opt-in per job only | Preserves local-first trust for browse/curate |

---

## Providers

| ID | Auth | Edit model | Invocation (v1) |
|---|---|---|---|
| `codex` | `~/.codex/auth.json` | `gpt-image-1.5` | `codex_image.py edit` |
| `antigravity` | Keychain `gemini/antigravity` | `gemini-3.1-flash-image` | `agy_image.py edit` |
| `grok` | Deferred until unattended desktop path is solid | Imagine edit | Adapter stub greyed until ready |

### Provider status probe

On dialog open and periodically while open:

```text
ProviderStatus {
  id,
  available: bool,       // auth + status script ok
  model: Option<String>,
  reason: Option<String> // "Sign in with codex login", "Quota resets …"
}
```

- Available → selectable.
- Unavailable → **disabled (grey)** with tooltip/reason; not hidden.
- If last-used is unavailable, selection falls back to first available (does not
  change saved last-used until user successfully runs a job with another
  provider).

---

## User experience

### Entry points

| Surface | Control |
|---|---|
| Viewer chrome | Sparkles icon (distinct from classic Pencil edit) |
| Library context menu | “Semantic Edit…” |
| Selection tray | Sparkles when tray non-empty |
| Keyboard (viewer) | `⇧E` (classic strip remains `E`) |

### Prompt dialog (shared)

```
┌──────────────────────────────────────────────────┐
│  ✦ Semantic Edit          [ Codex ▾ greyed… ]    │
│  1 photo  ·  or  “12 photos”                     │
├──────────────────────────────────────────────────┤
│  Soften midday light, keep skin tones natural… │
│                                                  │
├──────────────────────────────────────────────────┤
│  ☑ Use current look (recipe applied)   [default] │
│  ☐ From original only                            │
│                                                  │
│                         [Cancel]      [Run ✦]    │
└──────────────────────────────────────────────────┘
```

Rules:

- Multiline prompt is required (Run disabled when empty/whitespace).
- Provider control is a pick list or segmented control; greyed items stay
  visible.
- **Use current look** is checked by default (Key Decision).
- First successful Run with provider P updates `settings.semantic.last_provider = P`.
- First-run cloud consent sheet once per provider before the first upload to
  that provider (stored in settings).

### Individual (viewer)

1. Open dialog with current photo.
2. Run → job indicator on stage.
3. **Before | After** compare (split or wipe).
4. Actions: **Keep** (persist variant) · **Retry** · **Refine** (new prompt,
   previous output as reference when provider supports it) · **Discard**.

### Bulk (tray / multi)

1. Selection = tray, or “visible” / album if we later wire those scopes; v1 =
   **tray only** for bulk (clearest multi-select surface).
2. Same dialog; header shows count.
3. Shared prompt for all items.
4. Queue panel: thumb · status · error snippet.
5. Concurrency: **1** by default (quota-safe); optional 2–3 in advanced later.
6. Failures: skip and continue; item shows error; rest proceed.
7. Review: grid of finished results; multi Keep / Discard.

Cancel cancels **queued** work; in-flight job best-effort kill of the child
process.

---

## Data model

### Files

```
<data_dir>/semantic/
  <photo_uuid>/
    <variant_id>.png          # model output
    <variant_id>.meta.json    # prompt, provider, model, timestamps, source mode
```

- Paths never under watched roots.
- Discard deletes files + catalog row.
- Cache dir may hold transient downscales for upload.

### Catalog migration

```sql
CREATE TABLE semantic_variants (
  id            TEXT PRIMARY KEY,   -- uuid
  photo_id      TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
  provider      TEXT NOT NULL,      -- codex | antigravity | grok
  model         TEXT,
  prompt        TEXT NOT NULL,
  source_mode   TEXT NOT NULL,      -- with_recipe | original
  recipe_json   TEXT,               -- snapshot of recipe used if with_recipe
  output_relpath TEXT NOT NULL,     -- relative to data_dir/semantic/
  parent_id     TEXT,               -- refine chain
  status        TEXT NOT NULL,      -- ready | failed (failed rows optional)
  error         TEXT,
  created_at    INTEGER NOT NULL,
  width         INTEGER,
  height        INTEGER
);
CREATE INDEX semantic_variants_photo ON semantic_variants(photo_id, created_at);
```

Failed jobs may be log-only (no row) in v1 to keep the table “ready variants
only.”

### Settings (`settings.json`)

```json
{
  "semantic": {
    "last_provider": "codex",
    "consented_providers": ["codex"],
    "use_recipe_default": true
  }
}
```

---

## Pipeline

### Input image for the model

1. Decode original from disk.
2. Apply EXIF upright (existing pipeline).
3. If **Use current look**: `apply_recipe(image, photo.edit_recipe)`.
4. Downscale long edge to **2048** (configurable later) for cost/latency;
   store full-res model output as-is when returned.
5. Write temp PNG/JPEG under cache; pass path to provider adapter.

### Provider adapter

```rust
trait SemanticProvider {
    fn id(&self) -> ProviderId;
    fn probe(&self) -> ProviderStatus;
    fn edit(&self, req: EditRequest) -> Result<EditResponse, ProviderError>;
}
```

v1 adapters shell out to the existing Python skills (same models the agents
use). Parse JSON stdout for `paths`. Map non-zero exit / auth / quota to
`ProviderError` with user-facing strings.

### Job worker

- Single background worker (like scanner), channel of jobs.
- Emits UI events: `Queued`, `Started`, `Progress`, `Succeeded`, `Failed`,
  `Cancelled`.
- On success: move/copy output into `semantic/<photo_id>/`, insert catalog row,
  notify UI to show compare / refresh variant strip.

### Cache keys

Semantic variants are **not** mixed into classic thumbnail cache keys for the
original photo. Variant thumbs use their own cache key (`variant_id` + mtime).

---

## UI surfaces (placement)

| Chrome | Behavior |
|---|---|
| Viewer top bar | Sparkles → dialog for current photo |
| Viewer bottom (after result) | Keep / Discard / Refine |
| Viewer filmstrip under stage | Variant chips when any exist for this photo |
| Library tile hover | Optional later; v1 context menu only |
| Tray | Sparkles runs bulk dialog |
| Status bar | “Semantic: 2 running · 4 queued” while active |

Grey-out pattern matches existing disabled button styles (`tool_button` /
`primary_button` Disabled).

---

## Privacy & consent

1. Per-provider first-use modal: which service, that pixels leave the machine,
   link-style note to account settings.
2. Banner while any job is uploading/running.
3. README + this doc: Semantic Edit is optional cloud; browse/catalog/classic
   edit stay local.
4. No prompt/content telemetry from Goghle itself.

---

## Error handling

| Condition | UX |
|---|---|
| Provider not signed in | Option greyed; tooltip “Sign in with …” |
| Quota exceeded | Job fails; status message; provider may grey until re-probe |
| Decode failure | Job fails for that photo |
| Empty prompt | Run disabled |
| All providers grey | Run disabled; dialog explains none available |
| User cancels | Queued dropped; in-flight aborted if possible |

---

## Testing

- Unit: path layout, settings round-trip, recipe-vs-original input selection.
- Integration with **mock provider** (no network): queue ordering, cancel,
  catalog insert, discard cleanup.
- Manual: real Codex + Antigravity single + tray bulk on fixture photos.
- Never hit live APIs in CI.

---

## PR Plan

### PR 1 — Settings + catalog + storage layout
- Extend `UserSettings` with `semantic` block.
- Migration for `semantic_variants`.
- Helpers to resolve/create `data_dir/semantic/…` paths; discard cleanup.
- Tests for migration and path helpers.

### PR 2 — Provider probe + script adapters
- `SemanticProvider` trait; Codex + Antigravity adapters wrapping Python
  scripts.
- Probe API; map status to grey-out reasons.
- Mock provider for tests.

### PR 3 — Job worker + individual Run (headless-capable)
- Queue, events, temp input render (recipe default on).
- Persist variant on success.
- No fancy compare UI yet; status + open output path sufficient for review.

### PR 4 — Prompt dialog + viewer entry
- Shared prompt sheet (Iced).
- Sparkles entry, `⇧E`, consent once.
- Last-used provider selection + grey-out list.
- Before/after compare + Keep / Discard / Refine.

### PR 5 — Bulk tray workflow
- Multi-id jobs from tray.
- Queue strip UI; skip-on-error; cancel remaining.
- Review multi Keep/Discard.

### PR 6 — Polish
- Variant filmstrip on viewer.
- README + shortcut cheat sheet.
- Optional Grok adapter if unattended path exists; else remains grey stub.

---

## Open questions (resolved)

1. ~~Variant location~~ → **App-managed under data dir.**
2. ~~Default provider~~ → **Last used.**
3. ~~Recipe before AI~~ → **Default on.**
4. ~~Quota / unavailable~~ → **Grey out; no silent fallback.**

## Deferred

- Grok live adapter.
- Bulk scopes beyond tray (album / visible).
- Interactive refine with multi-reference.
- Higher concurrency presets.
- Local ML backends.

---

## Implementation notes for adapters

Codex:

```bash
python3 ~/.claude/skills/codex-image-gen/scripts/codex_image.py edit \
  "$PROMPT" "$INPUT" --name "$STEM" --out-dir "$OUT"
```

Antigravity:

```bash
python3 ~/.claude/skills/antigravity-image-gen/scripts/agy_image.py edit \
  "$PROMPT" "$INPUT" --name "$STEM" --out-dir "$OUT"
```

Parse JSON for `paths[0]`. Prefer absolute script paths from a config default
that matches the local skill install; allow override in settings later.
