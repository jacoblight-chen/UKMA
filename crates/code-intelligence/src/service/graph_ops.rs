//! Bounded graph traversal and export.

use super::*;

impl CodeIntelligenceService {
    /// `code.traverse` (CAPI-15): bounded free traversal. Unlike the
    /// caller/callee/dependency operations, hitting `max_nodes` records
    /// `truncated` instead of failing.
    pub fn traverse_graph(
        &self,
        ctx: &RequestContext,
        request: &TraverseQuery,
    ) -> CodeResult<TraverseResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        check_bounds(request.max_depth, request.max_nodes)?;
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;
        let start =
            index
                .symbols
                .get(&request.start_symbol_id)
                .ok_or_else(|| CodeError::NotFound {
                    resource: format!("symbol {}", request.start_symbol_id),
                })?;
        self.authorizer.check_symbol(ctx, start)?;

        let mut visited: Vec<String> = vec![request.start_symbol_id.clone()];
        let mut queue: Vec<(String, u32)> = vec![(request.start_symbol_id.clone(), 0)];
        let mut collected: Vec<CodeEdge> = Vec::new();
        let mut seen_edges: BTreeMap<(String, String, CodeEdgeKind), ()> = BTreeMap::new();
        let mut truncated = false;

        while let Some((node, depth)) = queue.pop() {
            if depth >= request.max_depth {
                continue;
            }
            let positions: &[usize] = match request.direction {
                Direction::In => index
                    .incoming
                    .get(&node)
                    .map(Vec::as_slice)
                    .unwrap_or_default(),
                Direction::Out => index
                    .outgoing
                    .get(&node)
                    .map(Vec::as_slice)
                    .unwrap_or_default(),
            };
            for position in positions {
                let edge = index.edge_at(*position);
                // `defines` is structural, never followed.
                if edge.kind == CodeEdgeKind::Defines {
                    continue;
                }
                if !request.edge_kinds.is_empty() && !request.edge_kinds.contains(&edge.kind) {
                    continue;
                }
                let neighbour = match request.direction {
                    Direction::In => edge.source.clone(),
                    Direction::Out => match &edge.target {
                        Some(target) => target.clone(),
                        None => continue,
                    },
                };
                let Some(symbol) = index.symbols.get(&neighbour) else {
                    continue;
                };
                if self.authorizer.check_symbol(ctx, symbol).is_err() {
                    continue;
                }
                let fingerprint = (
                    edge.source.clone(),
                    edge.target.clone().unwrap_or_default(),
                    edge.kind,
                );
                if seen_edges.insert(fingerprint, ()).is_none() {
                    collected.push(edge.clone());
                }
                if !visited.iter().any(|seen| seen == &neighbour) {
                    if visited.len() as u32 >= request.max_nodes {
                        truncated = true;
                        continue;
                    }
                    visited.push(neighbour.clone());
                    queue.push((neighbour, depth + 1));
                }
            }
        }
        collected.sort_by(|left, right| {
            (left.kind as u8, &left.source, &left.target).cmp(&(
                right.kind as u8,
                &right.source,
                &right.target,
            ))
        });
        let edges = build_page(collected, &request.page)?;
        Ok(TraverseResult {
            edges,
            visited_count: visited.len() as u32,
            truncated,
        })
    }

    /// `code.export_graph` (CAPI-18): render the code graph of a revision
    /// to dot / json / csv / triples via [`graph_engine::export`].
    pub fn export_graph(
        &self,
        ctx: &RequestContext,
        request: &ExportGraphQuery,
    ) -> CodeResult<GraphExport> {
        use graph_engine::export::{export_graph as render, ExportFormat};
        use graph_engine::ids::IdKind;
        use graph_engine::types::{GraphEdge, GraphNode, PropertyMap, PropertyValue};

        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let format = ExportFormat::from_wire_name(&request.format).ok_or_else(|| {
            CodeError::InvalidArgument {
                field: "format",
                reason: format!(
                    "`{}` is not a supported format (dot, json, csv, triples)",
                    request.format
                ),
            }
        })?;
        if request.max_nodes > 10_000 {
            return Err(CodeError::ResourceLimit {
                detail: "max_nodes must be <= 10000".into(),
            });
        }
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;

        let mut node_ids: Vec<String> = index.symbols.keys().cloned().collect();
        node_ids.sort();
        let truncated = request.max_nodes > 0 && node_ids.len() > request.max_nodes as usize;
        if truncated {
            node_ids.truncate(request.max_nodes as usize);
        }
        let kept: std::collections::BTreeSet<String> = node_ids.iter().cloned().collect();

        let mut code_edges: Vec<CodeEdge> = Vec::new();
        for edge in &index.edges {
            if !request.edge_kinds.is_empty() && !request.edge_kinds.contains(&edge.kind) {
                continue;
            }
            let Some(target) = &edge.target else {
                continue;
            };
            if !kept.contains(&edge.source) || !kept.contains(target) {
                continue;
            }
            code_edges.push(edge.clone());
        }
        code_edges.sort_by(|left, right| {
            (
                left.kind as u8,
                &left.source,
                left.target.clone().unwrap_or_default(),
            )
                .cmp(&(
                    right.kind as u8,
                    &right.source,
                    right.target.clone().unwrap_or_default(),
                ))
        });

        let graph_nodes: Vec<GraphNode> = node_ids
            .iter()
            .map(|id| {
                let symbol = index.symbols.get(id).expect("node id from the index");
                let mut properties = PropertyMap::new();
                properties.insert("name", PropertyValue::String(symbol.name.clone()));
                properties.insert(
                    "qualified_name",
                    PropertyValue::String(symbol.qualified_name.clone()),
                );
                properties.insert("language", PropertyValue::String(symbol.language.clone()));
                properties.insert(
                    "path",
                    PropertyValue::String(path_of(&symbol.definition).to_string()),
                );
                GraphNode::new(
                    canonical_id(IdKind::Node, id),
                    symbol.kind.as_graph_node_type(),
                    properties,
                )
            })
            .collect();
        let graph_edges: Vec<GraphEdge> = code_edges
            .iter()
            .map(|edge| {
                let target = edge.target.clone().unwrap_or_default();
                let mut properties = PropertyMap::new();
                if let Some(confidence) = edge.confidence {
                    properties.insert("confidence", PropertyValue::Float(confidence));
                }
                GraphEdge::new(
                    canonical_id(IdKind::Edge, &format!("{}|{}", edge.source, target)),
                    canonical_id(IdKind::Node, &edge.source),
                    canonical_id(IdKind::Node, &target),
                    edge.kind.as_graph_edge_type(),
                    properties,
                )
            })
            .collect();

        Ok(GraphExport {
            format: format.wire_name().to_string(),
            content: render(&graph_nodes, &graph_edges, format),
            node_count: node_ids.len() as u32,
            edge_count: code_edges.len() as u32,
            truncated,
        })
    }
}
