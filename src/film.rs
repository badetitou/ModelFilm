//! Replay a git history into frames of Structure's layer x domain matrix.
//!
//! Each sampled commit is checked out in a throwaway worktree, modelled by
//! `model-factory` in tree-sitter mode (SCIP per commit would be far too
//! slow), classified with Structure's own rules, and reduced to a compact
//! frame: cell sizes, aggregated call edges and the cells the interval touched.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use serde::Serialize;

use model_analysis::{cyclomatic_complexity, lines_of_code};
use model_core::Model;
use model_factory::{Build, BuildOptions};
use structure_classify::classify::{RuleSet, classify};
use structure_classify::matrix::build as build_matrix;
use structure_ir::ir::Language;
use structure_ir::model::LayerDef;

use crate::bridge;
use crate::git::{self, Commit, FileChange, Snapshot};

pub const VERSION: u32 = 1;

#[derive(Debug, Clone)]
pub struct Options {
    pub repo: PathBuf,
    pub rev: String,
    pub max_frames: usize,
    /// Disable the per-blob fragment cache (slower, useful to compare).
    pub cache: bool,
    /// Rules TOML overriding the language defaults (Structure's format).
    pub rules: Option<PathBuf>,
}

#[derive(Debug, Serialize)]
pub struct Film {
    pub version: u32,
    pub repo: String,
    pub root: String,
    pub rev: String,
    pub language: String,
    pub generated: u64,
    pub layers: Vec<LayerOut>,
    pub domains: Vec<String>,
    pub cells: Vec<CellMeta>,
    pub frames: Vec<Frame>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LayerOut {
    pub id: String,
    pub label: String,
    pub order: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct CellMeta {
    pub id: String,
    pub layer: String,
    pub domain: String,
}

#[derive(Debug, Serialize)]
pub struct Frame {
    pub sha: String,
    pub short: String,
    pub date: String,
    pub timestamp: i64,
    pub author: String,
    pub subject: String,
    /// Commits since the previous frame.
    pub commits: u32,
    /// Files changed since the previous frame (net diff).
    pub files: u32,
    pub totals: Totals,
    /// `[cell, symbols, loc, complexity]`, present cells only.
    pub cells: Vec<[u32; 4]>,
    /// `[from cell, to cell, calls]`.
    pub edges: Vec<[u32; 3]>,
    /// `[cell, files touched, added lines, deleted lines]` since the previous
    /// frame. The first frame marks every cell (the birth of the project).
    pub changed: Vec<[u32; 4]>,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Totals {
    pub symbols: u32,
    pub loc: u32,
    pub complexity: u32,
    pub edges: u32,
}

struct RawCell {
    id: String,
    layer: String,
    domain: String,
    symbols: u32,
    loc: u32,
    complexity: u32,
}

#[derive(Debug, Clone, Copy, Default)]
struct Changed {
    files: u32,
    added: u32,
    deleted: u32,
}

struct RawFrame {
    commit: Commit,
    commits: u32,
    files: u32,
    totals: Totals,
    cells: Vec<RawCell>,
    edges: Vec<(String, String, u32)>,
    changed: Vec<(String, Changed)>,
    file_cells: HashMap<String, Vec<String>>,
}

pub fn build(opts: &Options) -> anyhow::Result<Film> {
    let root = git::toplevel(&opts.repo)?;
    let commits = git::history(&root, &opts.rev)?;
    if commits.is_empty() {
        bail!("no commit in {} for {}", root.display(), opts.rev);
    }
    let picks = git::sample(commits.len(), opts.max_frames);
    let cache = if opts.cache {
        let dir = cache_dir();
        if let Some(dir) = &dir {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("creating the cache {}", dir.display()))?;
        }
        dir
    } else {
        None
    };

    eprintln!(
        "{}: {} commits, {} frames ({})",
        root.display(),
        commits.len(),
        picks.len(),
        if picks.len() == commits.len() {
            "all"
        } else {
            "sampled"
        }
    );

    let snapshot = Snapshot::new(&root, &commits[picks[0]].sha)?;
    let mut raw_frames: Vec<RawFrame> = Vec::with_capacity(picks.len());
    let mut rules: Option<RuleSet> = None;
    let mut layer_defs: Vec<LayerDef> = Vec::new();
    let mut language: Option<Language> = None;
    let mut separator = '/';
    let mut language_id: Option<String> = None;
    let mut previous: Option<(String, HashMap<String, Vec<String>>)> = None;
    let mut previous_pick: Option<usize> = None;

    for (n, &pick) in picks.iter().enumerate() {
        let commit = &commits[pick];
        if n > 0 {
            snapshot.checkout(&commit.sha)?;
        }
        let built = build_model(snapshot.path(), language_id.as_deref(), cache.as_deref())?;
        if language.is_none() {
            let Some(id) = built
                .detection
                .primary()
                .map(|l| l.language.as_str().to_string())
            else {
                eprintln!(
                    "[{:>3}/{}] {} {}  no source yet, skipped",
                    n + 1,
                    picks.len(),
                    commit.short,
                    &commit.date[..10.min(commit.date.len())],
                );
                continue;
            };
            let structure = structure_language(&id)?;
            let loaded = load_rules(opts.rules.as_deref(), structure)?;
            layer_defs = loaded.layers().defs().to_vec();
            separator = structure_lang::frontend(structure).module_separator();
            language = Some(structure);
            language_id = Some(id);
            rules = Some(loaded);
        }
        let language = language.context("language not detected")?;
        let rules = rules.as_ref().context("rules not loaded")?;

        let first = raw_frames.is_empty();
        let mut frame = frame_of(
            &built.model,
            language,
            separator,
            rules,
            commit,
            first,
            previous.as_ref(),
            &root,
        )?;
        frame.commits = match previous_pick {
            Some(previous) => (pick - previous) as u32,
            // The first frame is the project's birth, not an interval.
            None => 1,
        };
        let (cells, edges, changed) = (frame.cells.len(), frame.edges.len(), frame.commits);
        let file_cells = frame.file_cells.clone();
        previous = Some((commit.sha.clone(), file_cells));
        previous_pick = Some(pick);
        raw_frames.push(frame);

        eprintln!(
            "[{:>3}/{}] {} {}  {} cells, {} edges  ({} commits)",
            n + 1,
            picks.len(),
            commit.short,
            &commit.date[..10.min(commit.date.len())],
            cells,
            edges,
            changed,
        );
    }

    if raw_frames.is_empty() {
        bail!("no frame contains source code in {}", root.display());
    }

    let film = assemble(
        &root,
        &opts.rev,
        language_id.as_deref().unwrap_or(""),
        &layer_defs,
        raw_frames,
    );
    Ok(film)
}

fn build_model(path: &Path, language: Option<&str>, cache: Option<&Path>) -> anyhow::Result<Build> {
    let options = BuildOptions {
        scip: false,
        cache: None,
        fragment_cache_dir: cache.map(Path::to_path_buf),
        languages: language.map(|l| vec![l.to_string()]),
        ..BuildOptions::default()
    };
    model_factory::build(path, &options, &|_| {})
}

fn structure_language(id: &str) -> anyhow::Result<Language> {
    match id {
        "java" => Ok(Language::Java),
        "typescript" | "javascript" => Ok(Language::TypeScript),
        "pharo" => Ok(Language::Pharo),
        other => bail!(
            "language `{other}` has no Structure rules yet (java, typescript, pharo are supported)"
        ),
    }
}

fn load_rules(path: Option<&Path>, language: Language) -> anyhow::Result<RuleSet> {
    match path {
        Some(path) => {
            let text = std::fs::read_to_string(path)
                .with_context(|| format!("reading rules {}", path.display()))?;
            RuleSet::from_toml_str(&text)
                .with_context(|| format!("parsing rules {}", path.display()))
        }
        None => {
            let (text, name) = structure_lang::frontend(language).default_rules();
            RuleSet::from_toml_str(text).with_context(|| format!("parsing default {name}"))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn frame_of(
    model: &Model,
    language: Language,
    separator: char,
    rules: &RuleSet,
    commit: &Commit,
    first: bool,
    previous: Option<&(String, HashMap<String, Vec<String>>)>,
    root: &Path,
) -> anyhow::Result<RawFrame> {
    let graph = bridge::graph(model, language, separator);
    let classification = classify(&graph, rules, separator);
    let layers = rules.layers();
    let matrix = build_matrix(&graph, &classification, &layers, "", 0);

    let metrics = cell_metrics(&graph, model, &classification);
    let mut cells = Vec::with_capacity(matrix.cells.len());
    let mut file_cells: HashMap<String, Vec<String>> = HashMap::new();
    for cell in &matrix.cells {
        let metrics = metrics.get(&cell.id).copied().unwrap_or_default();
        cells.push(RawCell {
            id: cell.id.clone(),
            layer: cell.layer.as_str().to_string(),
            domain: cell.domain.clone(),
            symbols: cell.size as u32,
            loc: metrics.0,
            complexity: metrics.1,
        });
    }
    for (symbol_id, placement) in &classification.placements {
        let Some(entity) = model.by_key(symbol_id) else {
            continue;
        };
        let Some(file) = entity.file() else {
            continue;
        };
        let id = structure_ir::model::Cell::id_for(&placement.layer, &placement.domain);
        file_cells.entry(file.to_string()).or_default().push(id);
    }
    for ids in file_cells.values_mut() {
        ids.sort();
        ids.dedup();
    }

    let mut edges = Vec::new();
    for group in &matrix.edges {
        let Some(from) = matrix.cells.get(group.from) else {
            continue;
        };
        for &(to, weight) in &group.targets {
            let Some(to) = matrix.cells.get(to) else {
                continue;
            };
            edges.push((from.id.clone(), to.id.clone(), weight));
        }
    }
    edges.sort();

    let (changed, files) = if first {
        let changed = cells
            .iter()
            .map(|c| {
                (
                    c.id.clone(),
                    Changed {
                        files: 1,
                        added: c.loc,
                        deleted: 0,
                    },
                )
            })
            .collect();
        (changed, file_cells.len() as u32)
    } else {
        let previous = previous.context("previous frame missing")?;
        let changes = git::changes_between(root, &previous.0, &commit.sha)?;
        let changed = changed_cells(&changes, &file_cells, &previous.1);
        (changed, changes.len() as u32)
    };

    let totals = Totals {
        symbols: cells.iter().map(|c| c.symbols).sum(),
        loc: cells.iter().map(|c| c.loc).sum(),
        complexity: cells.iter().map(|c| c.complexity).sum(),
        // Links the matrix actually draws, not the raw symbol-level edges.
        edges: matrix.edges.iter().map(|g| g.targets.len() as u32).sum(),
    };
    Ok(RawFrame {
        commit: commit.clone(),
        commits: 1,
        files,
        totals,
        cells,
        edges,
        changed,
        file_cells,
    })
}

/// LOC and cyclomatic complexity of every cell, from its top-level entities.
///
/// A class range already contains its methods, and `cyclomatic_complexity`
/// sums a container's callables, so counting nested symbols again would
/// double the cell's size. Only top-level symbols (the ones the matrix places)
/// contribute.
fn cell_metrics(
    graph: &structure_ir::ir::Graph,
    model: &Model,
    classification: &structure_ir::model::Classification,
) -> HashMap<String, (u32, u32)> {
    let mut out: HashMap<String, (u32, u32)> = HashMap::new();
    for symbol in graph.symbols.iter().filter(|s| s.container.is_none()) {
        let Some(placement) = classification.placements.get(&symbol.id) else {
            continue;
        };
        let Some(entity) = model.by_key(&symbol.id) else {
            continue;
        };
        let id = structure_ir::model::Cell::id_for(&placement.layer, &placement.domain);
        let entry = out.entry(id).or_default();
        entry.0 += lines_of_code(entity);
        entry.1 += cyclomatic_complexity(model, entity.id());
    }
    out
}

fn changed_cells(
    changes: &[FileChange],
    current: &HashMap<String, Vec<String>>,
    previous: &HashMap<String, Vec<String>>,
) -> Vec<(String, Changed)> {
    let mut out: BTreeMap<String, Changed> = BTreeMap::new();
    for change in changes {
        // A file can move between cells (a package move, a layer rule change):
        // flash both the old and the new cell.
        let mut cells: Vec<&String> = Vec::new();
        if let Some(ids) = current.get(&change.path) {
            cells.extend(ids);
        }
        if let Some(ids) = previous.get(&change.path) {
            cells.extend(ids);
        }
        cells.sort();
        cells.dedup();
        for cell in cells {
            let entry = out.entry(cell.clone()).or_default();
            entry.files += 1;
            entry.added += change.added;
            entry.deleted += change.deleted;
        }
    }
    out.into_iter().collect()
}

/// Turn the per-frame names into indices shared by the whole film: a cell is
/// the same tile in every frame, so it can grow, shrink and disappear.
fn assemble(
    root: &Path,
    rev: &str,
    language: &str,
    layer_defs: &[LayerDef],
    raw: Vec<RawFrame>,
) -> Film {
    let mut layers: BTreeMap<String, LayerDef> = layer_defs
        .iter()
        .map(|d| (d.id.as_str().to_string(), d.clone()))
        .collect();
    let mut cells: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut domain_first: HashMap<String, (usize, u32)> = HashMap::new();

    for (frame_index, frame) in raw.iter().enumerate() {
        for cell in &frame.cells {
            layers
                .entry(cell.layer.clone())
                .or_insert_with(|| LayerDef {
                    id: structure_ir::model::LayerId::from(cell.layer.as_str()),
                    label: cell.layer.clone(),
                    order: u32::MAX.saturating_sub(1),
                });
            cells
                .entry(cell.id.clone())
                .or_insert_with(|| (cell.layer.clone(), cell.domain.clone()));
            let entry = domain_first
                .entry(cell.domain.clone())
                .or_insert((frame_index, 0));
            entry.1 = entry.1.max(cell.symbols);
        }
    }

    let mut layers: Vec<LayerOut> = layers
        .into_values()
        .map(|d| LayerOut {
            id: d.id.as_str().to_string(),
            label: d.label,
            order: if d.id.is_unknown() { u32::MAX } else { d.order },
        })
        .collect();
    layers.sort_by(|a, b| {
        (a.id == "unknown", a.order, &a.id).cmp(&(b.id == "unknown", b.order, &b.id))
    });
    let layer_rank: HashMap<&str, usize> = layers
        .iter()
        .enumerate()
        .map(|(i, l)| (l.id.as_str(), i))
        .collect();

    let mut domains: Vec<(String, usize, u32)> = domain_first
        .into_iter()
        .map(|(domain, (first, max))| (domain, first, max))
        .collect();
    domains.sort_by(|a, b| {
        (a.1, std::cmp::Reverse(a.2), &a.0).cmp(&(b.1, std::cmp::Reverse(b.2), &b.0))
    });
    let domains: Vec<String> = domains.into_iter().map(|(d, _, _)| d).collect();
    let domain_rank: HashMap<&str, usize> = domains
        .iter()
        .enumerate()
        .map(|(i, d)| (d.as_str(), i))
        .collect();

    let mut cell_metas: Vec<CellMeta> = cells
        .into_iter()
        .map(|(id, (layer, domain))| CellMeta { id, layer, domain })
        .collect();
    cell_metas.sort_by(|a, b| {
        let la = layer_rank
            .get(a.layer.as_str())
            .copied()
            .unwrap_or(usize::MAX);
        let lb = layer_rank
            .get(b.layer.as_str())
            .copied()
            .unwrap_or(usize::MAX);
        let da = domain_rank
            .get(a.domain.as_str())
            .copied()
            .unwrap_or(usize::MAX);
        let db = domain_rank
            .get(b.domain.as_str())
            .copied()
            .unwrap_or(usize::MAX);
        (la, da, &a.id).cmp(&(lb, db, &b.id))
    });
    let cell_index: HashMap<&str, u32> = cell_metas
        .iter()
        .enumerate()
        .map(|(i, c)| (c.id.as_str(), i as u32))
        .collect();

    let frames = raw
        .iter()
        .map(|frame| {
            let mut cells_out: Vec<[u32; 4]> = frame
                .cells
                .iter()
                .filter_map(|c| {
                    Some([
                        *cell_index.get(c.id.as_str())?,
                        c.symbols,
                        c.loc,
                        c.complexity,
                    ])
                })
                .collect();
            cells_out.sort_by_key(|c| c[0]);

            let mut edges_out: Vec<[u32; 3]> = frame
                .edges
                .iter()
                .filter_map(|(from, to, weight)| {
                    Some([
                        *cell_index.get(from.as_str())?,
                        *cell_index.get(to.as_str())?,
                        *weight,
                    ])
                })
                .collect();
            edges_out.sort_by(|a, b| (a[0], a[1]).cmp(&(b[0], b[1])));

            let mut changed_out: Vec<[u32; 4]> = frame
                .changed
                .iter()
                .filter_map(|(cell, changed)| {
                    Some([
                        *cell_index.get(cell.as_str())?,
                        changed.files,
                        changed.added,
                        changed.deleted,
                    ])
                })
                .collect();
            changed_out.sort_by_key(|c| c[0]);

            Frame {
                sha: frame.commit.sha.clone(),
                short: frame.commit.short.clone(),
                date: frame.commit.date.clone(),
                timestamp: frame.commit.timestamp,
                author: frame.commit.author.clone(),
                subject: frame.commit.subject.clone(),
                commits: frame.commits.max(1),
                files: frame.files,
                totals: frame.totals,
                cells: cells_out,
                edges: edges_out,
                changed: changed_out,
            }
        })
        .collect();

    Film {
        version: VERSION,
        repo: root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        ),
        root: root.display().to_string(),
        rev: rev.to_string(),
        language: language.to_string(),
        generated: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        layers,
        domains,
        cells: cell_metas,
        frames,
    }
}

fn cache_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            let home = PathBuf::from(std::env::var_os("HOME")?);
            Some(if cfg!(target_os = "macos") {
                home.join("Library/Caches")
            } else {
                home.join(".cache")
            })
        })?;
    Some(base.join("modelfilm").join("fragments"))
}

pub fn write(film: &Film, out: &Path) -> anyhow::Result<()> {
    if let Some(parent) = out.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    let tmp = out.with_extension(format!(
        "{}.tmp",
        out.extension().and_then(|e| e.to_str()).unwrap_or("json")
    ));
    let file =
        std::fs::File::create(&tmp).with_context(|| format!("creating {}", tmp.display()))?;
    serde_json::to_writer(std::io::BufWriter::new(file), film).context("writing the film JSON")?;
    std::fs::rename(&tmp, out).with_context(|| format!("moving {}", out.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::Commit;

    fn commit(sha: &str) -> Commit {
        Commit {
            sha: sha.into(),
            short: sha.into(),
            date: "2020-01-01T00:00:00+00:00".into(),
            timestamp: 0,
            author: "A".into(),
            subject: "s".into(),
        }
    }

    #[test]
    fn assemble_keeps_cell_identity_across_frames() {
        let raw = vec![
            RawFrame {
                commit: commit("a"),
                commits: 1,
                files: 1,
                totals: Totals::default(),
                cells: vec![
                    RawCell {
                        id: "business:account".into(),
                        layer: "business".into(),
                        domain: "account".into(),
                        symbols: 2,
                        loc: 10,
                        complexity: 3,
                    },
                    RawCell {
                        id: "model:catalog".into(),
                        layer: "model".into(),
                        domain: "catalog".into(),
                        symbols: 1,
                        loc: 4,
                        complexity: 1,
                    },
                ],
                edges: vec![],
                changed: vec![],
                file_cells: HashMap::new(),
            },
            RawFrame {
                commit: commit("b"),
                commits: 1,
                files: 1,
                totals: Totals::default(),
                cells: vec![RawCell {
                    id: "business:account".into(),
                    layer: "business".into(),
                    domain: "account".into(),
                    symbols: 3,
                    loc: 12,
                    complexity: 4,
                }],
                edges: vec![],
                changed: vec![(
                    "business:account".into(),
                    Changed {
                        files: 1,
                        added: 2,
                        deleted: 1,
                    },
                )],
                file_cells: HashMap::new(),
            },
        ];
        let film = assemble(Path::new("/tmp/repo"), "HEAD", "java", &[], raw);
        assert_eq!(film.domains, vec!["account", "catalog"]);
        assert_eq!(film.cells.len(), 2);
        assert_eq!(film.frames[1].cells, vec![[0, 3, 12, 4]]);
        assert_eq!(film.frames[1].changed, vec![[0, 1, 2, 1]]);
    }
}
