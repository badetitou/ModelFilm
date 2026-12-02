# ModelFilm

A film of a codebase's **layer × domain** structure over its git history, in the
spirit of Gource but semantic: the picture is not the file tree, it is the
architecture Structure computes from the code.

```
git log --first-parent
        │
        ▼
   sampled commits ──► throwaway worktree ──► Model (tree-sitter)
        │                                        │
        │                                        ▼
        │                             Structure IR graph
        │                                        │
        │                                        ▼
        │                          rules.toml (layers, domains)
        │                                        │
        ▼                                        ▼
   per-interval git diff  ──────────────► compact film JSON
                                                 │
                                                 ▼
                                       Canvas player (2 views)
```

Two views share one frame stream:

- **Matrice** — one row per layer (`ui`, `api`, `business`, `model`…), one
  column per domain (`catalog`, `order`, `account`…). A tile is a cell; its
  colour and label reflect symbol count, LOC or cyclomatic complexity. Columns
  are ordered by first appearance, so the matrix grows to the right as the film
  plays. Cells touched by the interval flash warm.
- **Graphe** — domains are nodes, call edges are lifted to arcs between
  domains, with particles travelling along active links. Node radius follows
  the selected metric.

## Build a film

```sh
cargo build --release

# 240 evenly spaced first-parent commits (default)
./target/release/film build path/to/repo --out film.json

# every commit
./target/release/film build path/to/repo --max-frames 0 --out film.json

# a range, with custom Structure rules
./target/release/film build path/to/repo --rev v2.0 --out film.json --rules .structure/rules.toml
```

Progress goes to stderr. A film is a single JSON file: global layer/domain
tables, cell metadata, then one compact frame per sampled commit.

Then play it:

```sh
./target/release/film serve film.json
# http://127.0.0.1:4310
```

No repository at hand? Play the bundled sample:

```sh
./target/release/film serve examples/jpetstore-6.json
```

The player is embedded in the binary (plain ES modules and Canvas, no Node
build). `film.json` is served next to it; any static server works if you drop
the `player/` files beside the JSON served as `film.json`.

### Keys

| key | action |
| --- | --- |
| `space` | play / pause |
| `←` `→` | previous / next frame |
| `1` `2` | matrix / graph |
| `m` | cycle tile metric (symbols → LOC → complexity) |

## How a frame is computed

1. `git log --first-parent --reverse` gives the story; `--max-frames N` picks
   `N` commits evenly, always keeping the first source commit and HEAD.
2. Each pick is checked out in a detached, throwaway worktree.
3. `model-factory` builds a `Model` with **tree-sitter only** (`scip: false`).
   A SCIP index per commit would dominate the runtime; syntactic relations are
   enough for the architecture view. The fragment cache is keyed by git blob,
   so unchanged files are not re-parsed between frames (~0.4 s/frame on a small
   Java project).
4. `src/bridge.rs` converts the Model into `structure_ir::Graph`: top-level
   types, callables and fields keep their container, annotations, package and
   supertypes; `Calls`/`References` become Structure `Call`/`Uses` edges.
5. Structure's own classifier (`structure-classify`) applies the language's
   default TOML rules (or `--rules`), then `matrix::build` aggregates top-level
   symbols and lifted edges into layer × domain cells.
6. `git diff --numstat` between consecutive sampled commits summarises what the
   interval touched, mapped back to cells through the files of each frame. A
   sampled frame therefore never claims to be a single commit: it carries the
   whole interval's changes.

## Supported languages

Whatever Model can extract and Structure has rules for: **Java**, **TypeScript**
and **Pharo**. Java and TypeScript use Model's tree-sitter frontends; Pharo uses
the Tonel frontend. Other languages fail with a clear message rather than
guessing layers.

## Layout

```
src/main.rs     CLI (build, serve)
src/git.rs      history, sampling, worktree snapshots, interval diffs
src/film.rs     replay loop, classification, compact frames
src/bridge.rs   Model -> structure_ir::Graph
src/serve.rs    tiny static server with the player embedded
player/         index.html, style.css, main.js, matrix.js, graph.js, scale.js
```

## Dependencies

`model-factory`, `model-core`, `model-analysis` are used from crates.io
(0.9). `structure-ir`, `structure-classify` and `structure-lang` are currently
**path dependencies** on a local `../Structure` checkout because those crates
are not published yet. Once they are on crates.io, replace the three paths in
`Cargo.toml` with versions.

## Limits

- `--first-parent` only: feature-branch work is folded into its merge commit.
- Sampling keeps the JSON small and the replay fast; `--max-frames 0` is exact
  but slow on large histories.
- Synthetic edges rely on Model's name resolution when SCIP is off. Ambiguous
  or dynamic calls are undercounted; this is a view of the architecture, not a
  call-graph oracle.
- Layer rules are Structure's; a project whose conventions differ should pass
  its own `--rules` TOML.
