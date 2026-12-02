//! Model -> Structure IR.
//!
//! Structure's classifier is the part worth reusing: it turns a symbol graph
//! into a layer x domain matrix with rules that are plain TOML. This bridge
//! gives it the same shape of graph it gets from its own frontends, from a
//! [`Model`] built by `model-factory`.

use std::collections::HashSet;

use model_core::{EntityKind, EntityRef, Model, RelationKind, Value};
use structure_ir::ir::{Edge, EdgeKind, Graph, Language, Range, Symbol, SymbolKind};

/// Build a symbol graph the Structure classifier understands.
///
/// Only entities that can be a matrix cell are kept: types, callables and
/// fields. Namespaces, files and locals belong to the source, not to the
/// structure. Callables keep their enclosing type as `container`, so an edge
/// between two methods is lifted to the edge between their classes.
pub fn graph(model: &Model, language: Language, module_separator: char) -> Graph {
    let mut symbols = Vec::new();
    let mut kept: HashSet<&str> = HashSet::new();

    for entity in model.entities() {
        if entity.external() {
            continue;
        }
        let Some(kind) = symbol_kind(entity.kind()) else {
            continue;
        };
        let Some(file) = entity.file() else {
            continue;
        };
        let container = entity
            .parent()
            .filter(|p| symbol_kind(p.kind()).is_some())
            .map(|p| p.key().to_string());
        let range = entity.range().map_or_else(
            || Range {
                start_line: 0,
                start_col: 0,
                end_line: 0,
                end_col: 0,
            },
            |r| Range {
                start_line: r.start_line,
                start_col: r.start_col,
                end_line: r.end_line,
                end_col: r.end_col,
            },
        );
        let name_range = entity.name_range().map_or(range, |r| Range {
            start_line: r.start_line,
            start_col: r.start_col,
            end_line: r.end_line,
            end_col: r.end_col,
        });
        let mut supertypes: Vec<String> = entity
            .targets(&RelationKind::Inherits)
            .chain(entity.targets(&RelationKind::Implements))
            .map(|t| t.name().to_string())
            .collect();
        supertypes.sort();
        supertypes.dedup();

        let id = entity.key().to_string();
        kept.insert(entity.key());
        symbols.push(Symbol {
            id,
            kind,
            name: entity.name().to_string(),
            container,
            file: file.to_string(),
            range,
            name_range,
            annotations: annotations(entity),
            supertypes,
            package: package_of(entity, module_separator),
            ports: Vec::new(),
        });
    }

    let mut edges = Vec::new();
    for relation in model.relations() {
        let Some(kind) = edge_kind(relation.kind()) else {
            continue;
        };
        let (from, to) = (relation.from(), relation.to());
        if from.external() || to.external() {
            continue;
        }
        if !kept.contains(from.key()) || !kept.contains(to.key()) {
            continue;
        }
        edges.push(Edge {
            from: from.key().to_string(),
            to: to.key().to_string(),
            kind,
        });
    }

    Graph {
        root: String::new(),
        language,
        symbols,
        edges,
    }
}

fn symbol_kind(kind: EntityKind) -> Option<SymbolKind> {
    match kind {
        EntityKind::Class | EntityKind::Struct => Some(SymbolKind::Class),
        EntityKind::Interface | EntityKind::Trait | EntityKind::TypeAlias => {
            Some(SymbolKind::Interface)
        }
        EntityKind::Enum => Some(SymbolKind::Enum),
        EntityKind::Method => Some(SymbolKind::Method),
        EntityKind::Constructor => Some(SymbolKind::Constructor),
        EntityKind::Function => Some(SymbolKind::Function),
        EntityKind::Field | EntityKind::Property | EntityKind::Constant => Some(SymbolKind::Field),
        EntityKind::Namespace | EntityKind::File | EntityKind::Variable => None,
    }
}

fn edge_kind(kind: &RelationKind) -> Option<EdgeKind> {
    match kind {
        RelationKind::Calls => Some(EdgeKind::Call),
        RelationKind::References => Some(EdgeKind::Uses),
        RelationKind::Implements => Some(EdgeKind::Implements),
        RelationKind::Inherits => Some(EdgeKind::Extends),
        // Imports, declared types, accesses and derived facts are not calls:
        // Structure's own graph leaves them out too.
        _ => None,
    }
}

/// Annotation/decorator simple names (`@Service`, `@Component`), which the
/// layer rules match on.
fn annotations(entity: EntityRef<'_>) -> Vec<String> {
    let mut out = Vec::new();
    for key in ["annotations", "decorators"] {
        match entity.props().get(key) {
            Some(Value::List(values)) => {
                for value in values {
                    if let Value::Str(s) = value {
                        out.push(s.clone());
                    }
                }
            }
            Some(Value::Str(s)) => out.push(s.clone()),
            _ => {}
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Java package or TypeScript directory path, from the namespace chain Model
/// builds above every entity.
fn package_of(entity: EntityRef<'_>, separator: char) -> Option<String> {
    let mut segments: Vec<&str> = Vec::new();
    let mut current = entity.parent();
    while let Some(parent) = current {
        match parent.kind() {
            EntityKind::Namespace => segments.push(parent.name()),
            EntityKind::File => break,
            _ => {}
        }
        current = parent.parent();
    }
    if segments.is_empty() {
        return None;
    }
    segments.reverse();
    Some(segments.join(&separator.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_map_to_structure_kinds() {
        assert_eq!(symbol_kind(EntityKind::Class), Some(SymbolKind::Class));
        assert_eq!(
            symbol_kind(EntityKind::Interface),
            Some(SymbolKind::Interface)
        );
        assert_eq!(
            symbol_kind(EntityKind::Function),
            Some(SymbolKind::Function)
        );
        assert_eq!(symbol_kind(EntityKind::Namespace), None);
        assert_eq!(symbol_kind(EntityKind::Variable), None);
    }

    #[test]
    fn calls_and_types_map_to_structure_edges() {
        assert_eq!(edge_kind(&RelationKind::Calls), Some(EdgeKind::Call));
        assert_eq!(
            edge_kind(&RelationKind::Implements),
            Some(EdgeKind::Implements)
        );
        assert_eq!(edge_kind(&RelationKind::Imports), None);
        assert_eq!(edge_kind(&RelationKind::DeclaredType), None);
    }
}
