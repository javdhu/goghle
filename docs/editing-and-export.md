# Editing and export

Goghle treats watched files as immutable originals. Each photo may have one
row in `edit_recipes`, keyed by `photo_id`; the row stores a version and a JSON
recipe so future recipe versions can be migrated independently of photo,
album, people, place, or duplicate metadata.

Decode order is deliberate: decode original, normalize EXIF orientation, apply
the normalized crop, apply recipe quarter-turn rotation, apply tonal/color
adjustments, then resize for the view, thumbnail, or export. Crop coordinates
are relative to the upright image. The recipe JSON participates in thumbnail
cache keys, so an edit cannot reuse an unedited cached render.

`E` opens the viewer edit strip. Changes preview immediately but only **Apply**
writes the recipe. **Reset draft** starts a neutral draft; **Revert original**
deletes the recipe row. Auto-fix is deterministic and reversible: it computes a
bounded exposure correction from mean luminance and adds mild contrast.

The existing ordered export route accepts current photo, visible results, tray,
or album order. It can either byte-copy originals or render JPEG copies with
resize, quality, metadata, and numbering options. Metadata preservation copies
the source JPEG EXIF APP1 segment into a rendered JPEG; unsupported source
formats or metadata containers are exported without metadata. Strip metadata
never copies that segment. Exports never write beside or over the source unless
the user explicitly chooses such a destination.

Current limits: crop uses a centered square preset instead of an interactive
crop box; straighten, highlights/shadows, sidecars, collision prompts, and full
IPTC/XMP metadata rewriting are deferred.

## Semantic Edit (planned)

Natural-language transforms via Codex / Antigravity (cloud, opt-in) produce
**app-managed variants** under the Goghle data directory — never over originals.
See [semantic-edit.md](./semantic-edit.md) for locked decisions (last-used
provider, recipe applied by default, unavailable providers greyed out) and the
PR plan.
