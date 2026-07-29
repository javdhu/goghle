# People, Places, and Duplicates

## Product position

Goghle should make a large local library easier to explore without making
decisions behind the owner's back. People, Places, and Duplicates are optional
views over the existing folder-respecting catalog. They never move, rewrite,
upload, hide, merge, or delete an original without a separate, explicit user
action.

The governing rule is **automation is never surprise-on**:

- Indexing ordinary file and EXIF metadata remains part of adding a folder.
- Face analysis and duplicate analysis require an informed opt-in.
- Analysis results begin as suggestions, not facts.
- Every bulk action has a review screen that shows its scope and effect.
- Turning a feature off stops its background work. Users can also erase its
  derived data without affecting photos, albums, captions, or stars.

This is more than a permission dialog. Silent face processing can feel like
surveillance even when it is local, and silent duplicate cleanup can destroy
meaningful variants. Goghle earns trust by letting people ask for help,
inspect the evidence, correct it, and remain in control.

## Privacy and data defaults

All three capabilities are local-first. Goghle does not upload photos,
face crops, embeddings, coordinates, hashes, names, or inferred relationships.
No network service is required for analysis. A future optional map or place-name
provider must be a distinct opt-in, disclose exactly what coordinates leave the
device, and remain unnecessary for core place browsing.

Defaults:

- **People analysis: off.** No model download, face detection, embedding, or
  identity grouping occurs until the user enables it for chosen folders.
- **Places: metadata-only.** Existing EXIF coordinates may be indexed during
  the normal local scan, but Goghle makes no network request and infers no
  home/work labels. The user can hide location features or clear indexed
  coordinates from the catalog; originals are untouched.
- **Duplicate analysis: off.** Cheap catalog metadata can identify candidates,
  but full-file hashing and visual similarity run only from an explicit
  "Find duplicates" action or an enabled local background setting.
- Derived face crops, embeddings, cluster membership, duplicate fingerprints,
  and place labels live in the local catalog or application data directory.
- Backup/export of this sensitive derived data is excluded by default and,
  if added, requires a clearly labeled choice.

Settings should show whether each analysis is enabled, which folders are in
scope, last-run status, approximate disk use, and a **Delete analysis data**
action. Removing analysis data must not remove user albums or originals.

## People

### Experience

People is an opt-in exploration tool, not automatic identity recognition.
Enabling it explains that a bundled local model will scan selected folders and
create unnamed groups. Progress is visible and pausable. The first destination
is a review queue:

1. Goghle shows an unnamed group with representative face crops and source
   photo context.
2. The user can confirm that the faces belong together, split mistakes, dismiss
   individual detections, or leave the group unnamed.
3. Naming is optional. A confirmed name creates a local person label; it never
   writes identity metadata into originals by default.
4. Confirmed people become explorable collections and search terms. Ambiguous
   matches stay in a separate **Review suggestions** queue and never appear as
   confirmed.

The UI must communicate confidence through words and review state, not opaque
scores. Useful explanations include "These faces look similar" and "Suggested
because it resembles photos you confirmed," with links back to source photos.
Users can undo a merge, split a cluster, rename or delete a person, and exclude
a photo or folder from future analysis.

Children and other sensitive subjects receive no special hidden processing:
the same explicit opt-in, local-only storage, and deletion controls apply.
Goghle does not infer age, gender, ethnicity, emotion, relationships, or
other personal attributes.

### Future data model

Do not add tables until a local model and review workflow are ready to exercise
them. The likely additive shape is:

- `face_detections`: photo id, model/version, normalized bounds, confidence,
  and review state.
- `face_embeddings`: detection id plus versioned local embedding blob.
- `people`: optional display name and lifecycle timestamps.
- `person_faces`: confirmed/suggested/rejected membership with provenance.

Model version and provenance are mandatory so re-analysis can coexist with
confirmed user decisions. Derived rows should cascade when a photo leaves the
catalog, while named-person deletion must be deliberate and auditable in UI.

No face model, model downloader, network recognition service, or hidden
background detector belongs in the current phase.

## Places

### Experience

Places starts with coordinates already embedded in photos. It should be useful
without a map or internet connection:

- A collapsed Places section can group photos by user-created labels or coarse
  coordinate regions.
- Moments may show a place label only when the source and confidence are clear.
- A list and simple local coordinate canvas can precede third-party map tiles.
- Selecting a place always reveals the photos and the rule that included them.
- Photos without GPS remain ordinary library photos, not errors.

Manual labels such as "Lake cabin" attach to a selected photo set or a
user-defined area. They do not modify originals unless a future metadata-write
flow is separately confirmed. Reverse geocoding is deferred. If offered later,
users choose between no lookup, an offline gazetteer, or a disclosed network
provider. Exact coordinates should not be sent merely because Places was
opened.

### Foundation now

The scanner stores valid EXIF latitude and longitude as nullable decimal-degree
columns. Both coordinates are populated together; malformed, incomplete, or
out-of-range GPS remains null. This is passive local metadata indexing and does
not activate a Places product surface.

The schema is intentionally small. Place labels, regions, geocoder provenance,
and map caches should be additive tables when their UX exists.

## Duplicates

### Definitions and review flow

"Duplicate" is not one condition. Goghle should separate:

1. **Exact files**: identical full-file content hash. These are safest to call
   duplicates, though copies in separate folders may still be intentional.
2. **Same image, different file**: decoded pixels or a robust fingerprint match
   despite metadata, encoding, or resize differences.
3. **Similar shots**: burst frames or visually related photos. These are for
   comparison and curation, never deletion recommendations.

The review screen groups candidates and explains why each group exists. It
shows full paths, folder context, dimensions, file size, capture time, format,
stars, captions, album membership, edits, and a zoomable comparison. A proposed
"keep" choice is only a convenience and must preserve the most curated item by
default; Goghle never silently chooses based only on resolution or age.

Actions are explicit per group or selected groups:

- **Not duplicates** records a durable rejection for the fingerprint version.
- **Keep both** leaves files and catalog organization unchanged.
- **Reveal files** supports cleanup in the file manager.
- A future **Move to Trash** must name every affected file, preserve the kept
  copy, require confirmation, use the operating-system trash rather than
  permanent deletion, and offer a catalog-level recovery explanation.

Album membership, captions, stars, and edit recipes complicate consolidation.
Goghle must not merge those records or retarget references until a dedicated
conflict review is designed. Detection can ship before deletion.

### Foundation now

The photo row has a nullable `content_hash` placeholder and a partial index for
future exact-match lookup. Normal scanning does not hash files: reading every
byte would make folder indexing slower and increase drive activity. A later
explicit duplicate-analysis worker can compute a documented, versioned
cryptographic hash, cache it against file size and modification identity, and
invalidate it when the source changes.

Perceptual hashes, decoded-pixel hashes, candidate groups, review decisions,
and deletion operations are deferred. They should use separate additive tables
rather than overload `content_hash`.

## Information architecture

Do not show an active People or Duplicates destination before it can explain
itself and produce a useful result. A tasteful collapsed **Coming later —
opt-in** label is acceptable in release notes or settings, but an inert primary
sidebar item creates false affordance and should be avoided.

When functional:

- People and Places are secondary, collapsed exploration sections beneath the
  three primary models: Folders, Albums, and Moments.
- Find Duplicates is a library tool that opens a review workspace, not a
  permanent source mixed with folders.
- Search chips identify provenance: `Person: Maya (confirmed)`,
  `Place: Lake cabin (manual)`, or `Location: near … (GPS)`.
- Every generated collection has **Why am I seeing this?**, settings, pause,
  and clear-derived-data affordances nearby.

## Phased rollout and gates

### Phase A — metadata foundation

- Index valid EXIF GPS locally into nullable catalog fields.
- Reserve a nullable exact-content hash field without computing it.
- Publish privacy, scope, and deletion semantics.

Gate: migrations are non-breaking, rescans preserve curation, GPS extraction is
tested, and normal scan performance does not add full-file hashing.

### Phase B — Places without network dependency

- Add location presence filters and manual place labels.
- Add coordinate/list exploration with clear missing-location states.
- Evaluate an optional bundled offline gazetteer.

Gate: no request leaves the device by default; users can inspect provenance and
clear catalog location data.

### Phase C — exact duplicate review

- Add an explicit, cancellable local hashing job with progress and drive-scope
  selection.
- Ship exact-file groups, durable "not duplicate" decisions, comparison, and
  reveal/keep-both actions.
- Defer destructive cleanup until metadata-reference conflicts are handled.

Gate: changed files invalidate hashes, candidate rationale is visible, and no
file operation can occur outside a confirmation screen.

### Phase D — opt-in People pilot

- Bundle and version a local face detector/embedding model.
- Analyze only selected folders after informed consent.
- Ship unnamed clusters, confirmation/split/dismiss tools, pause, and complete
  derived-data deletion before named people or search integration.

Gate: acceptable performance on supported hardware, bounded disk use, no
network traffic, model/version provenance, and user corrections survive safe
re-analysis.

### Phase E — richer similarity

- Add visual duplicate fingerprints and burst comparison after exact duplicate
  review is trusted.
- Promote confirmed people and optional place names into search and Moments.

Gate: similar is never presented as exact, inferred identity never appears as
confirmed, and all automation remains reversible and explainable.

## Explicitly deferred

- Face recognition models, downloads, training, inference, and People UI.
- Cloud recognition, cloud geocoding, telemetry, and remote map dependencies.
- Reverse geocoding and automatic home/work or relationship inference.
- Full-file hashing during ordinary scans.
- Perceptual similarity, burst ranking, and automatic "best shot" selection.
- Automatic metadata merging, file deletion, trash operations, or rewriting
  originals.
- Any sidebar destination that looks usable before its review workflow exists.
