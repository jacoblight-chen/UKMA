//! HNSW approximate nearest neighbour index (§25.2/§25.3 defaults:
//! `M=16`, `ef_construction=200`, `ef_search=64`).
//!
//! Deterministic by construction: level assignment uses a seeded LCG, so index
//! shape is reproducible for a given insertion order (required for golden tests
//! and for `ML-003` index-generation switches).
//!
//! Deletions are tombstones: a deleted point stops appearing in results but keeps
//! its graph edges, so deletion never destroys reachability for other points.

use std::collections::HashMap;

use storage_ports::Metric;

/// HNSW build/search parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HnswConfig {
    /// Neighbours per node on layers above 0 (§29.2 `M=16`).
    pub m: usize,
    /// Neighbours on layer 0 (conventionally `2*M`).
    pub m0: usize,
    /// Candidate list size during construction (§29.2 `ef_construction=200`).
    pub ef_construction: usize,
    /// Candidate list size during search (§29.2 `ef_search=64`).
    pub ef_search: usize,
    /// Seed for deterministic level assignment.
    pub seed: u64,
}

impl Default for HnswConfig {
    fn default() -> Self {
        Self {
            m: 16,
            m0: 32,
            ef_construction: 200,
            ef_search: 64,
            seed: 0x5EED_1234_ABCD_0001,
        }
    }
}

impl HnswConfig {
    /// Validate parameters; zero neighbours or candidate lists are rejected.
    pub fn validate(&self) -> Result<(), String> {
        if self.m == 0 || self.m0 == 0 {
            return Err("m and m0 must be >= 1".into());
        }
        if self.ef_construction < self.m {
            return Err("ef_construction must be >= m".into());
        }
        if self.ef_search == 0 {
            return Err("ef_search must be >= 1".into());
        }
        Ok(())
    }

    /// Normalisation factor for exponential level sampling.
    fn level_factor(&self) -> f64 {
        1.0 / (self.m as f64).ln()
    }
}

#[derive(Debug, Clone)]
struct Node {
    id: String,
    vector: Vec<f32>,
    /// Highest layer this node participates in.
    level: usize,
    /// `neighbours[layer]` = node indices.
    neighbours: Vec<Vec<usize>>,
    deleted: bool,
    metadata: Vec<(String, String)>,
}

/// Balance between similarity and distance so one comparison function works.
fn score(metric: Metric, left: &[f32], right: &[f32]) -> f64 {
    // Higher is always better here: for L2 we negate the distance.
    match metric {
        Metric::Cosine => {
            let mut dot = 0.0f64;
            let mut ln = 0.0f64;
            let mut rn = 0.0f64;
            for (a, b) in left.iter().zip(right.iter()) {
                dot += f64::from(*a) * f64::from(*b);
                ln += f64::from(*a) * f64::from(*a);
                rn += f64::from(*b) * f64::from(*b);
            }
            if ln == 0.0 || rn == 0.0 {
                0.0
            } else {
                dot / (ln.sqrt() * rn.sqrt())
            }
        }
        Metric::Dot => left
            .iter()
            .zip(right.iter())
            .map(|(a, b)| f64::from(*a) * f64::from(*b))
            .sum(),
        Metric::L2 => {
            let sum: f64 = left
                .iter()
                .zip(right.iter())
                .map(|(a, b)| {
                    let delta = f64::from(*a) - f64::from(*b);
                    delta * delta
                })
                .sum();
            -sum.sqrt()
        }
    }
}

/// One search result.
#[derive(Debug, Clone, PartialEq)]
pub struct HnswHit {
    /// Logical id.
    pub id: String,
    /// Score (higher is better; L2 scores are negated distances).
    pub score: f64,
    /// Stored metadata.
    pub metadata: Vec<(String, String)>,
}

/// Hierarchical navigable small world index.
#[derive(Debug)]
pub struct Hnsw {
    config: HnswConfig,
    metric: Metric,
    dimensions: usize,
    nodes: Vec<Node>,
    /// id → slot in `nodes` (RM-F5): an insert/delete/lookup is O(1) instead
    /// of a linear scan. `nodes` never shrinks (slots are tombstoned, never
    /// removed), so a slot index stays valid for the life of the index.
    id_index: HashMap<String, usize>,
    entry_point: Option<usize>,
    max_level: usize,
    rng_state: u64,
}

impl Hnsw {
    /// Create an index for a fixed dimension/metric/profile.
    pub fn new(config: HnswConfig, metric: Metric, dimensions: usize) -> Result<Self, String> {
        config.validate()?;
        if dimensions == 0 {
            return Err("dimensions must be >= 1".into());
        }
        let rng_state = config.seed;
        Ok(Self {
            config,
            metric,
            dimensions,
            nodes: Vec::new(),
            id_index: HashMap::new(),
            entry_point: None,
            max_level: 0,
            rng_state,
        })
    }

    /// Configuration in use.
    pub fn config(&self) -> HnswConfig {
        self.config
    }

    /// Highest layer present in the graph (diagnostics/tests).
    pub fn max_level(&self) -> usize {
        self.max_level
    }

    /// Highest layer a given id participates in, if indexed.
    pub fn level_of(&self, id: &str) -> Option<usize> {
        self.id_index.get(id).map(|slot| self.nodes[*slot].level)
    }

    /// The live vector stored for `id`, if the point is indexed.
    ///
    /// Exists for the Matryoshka two-stage retrieval (FC-C2): the coarse
    /// (truncated-dimension) stage recalls a shortlist through the graph and
    /// the fine stage re-scores exactly those ids at full dimension, which
    /// needs read access to the stored vector without a graph search.
    pub fn vector(&self, id: &str) -> Option<&[f32]> {
        self.id_index
            .get(id)
            .map(|slot| &self.nodes[*slot])
            .filter(|node| !node.deleted)
            .map(|node| node.vector.as_slice())
    }

    /// Number of indexed (non-deleted) points.
    pub fn len(&self) -> usize {
        self.nodes.iter().filter(|node| !node.deleted).count()
    }

    /// Whether the index holds no live points.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    // Deterministic uniform in (0,1).
    fn next_uniform(&mut self) -> f64 {
        // Numerical Recipes LCG constants.
        self.rng_state = self
            .rng_state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let value = (self.rng_state >> 11) as f64 / (1u64 << 53) as f64;
        value.max(f64::MIN_POSITIVE)
    }

    fn sample_level(&mut self) -> usize {
        let factor = self.config.level_factor();
        let uniform = self.next_uniform();
        (-uniform.ln() * factor).floor() as usize
    }

    fn capacity(&self, layer: usize) -> usize {
        if layer == 0 {
            self.config.m0
        } else {
            self.config.m
        }
    }

    fn greedy(&self, query: &[f32], entry: usize, layer: usize) -> usize {
        let mut current = entry;
        let mut current_score = score(self.metric, query, &self.nodes[current].vector);
        loop {
            let mut improved = false;
            if let Some(neighbours) = self.nodes[current].neighbours.get(layer) {
                for neighbour in neighbours.clone() {
                    let candidate = score(self.metric, query, &self.nodes[neighbour].vector);
                    if candidate > current_score {
                        current_score = candidate;
                        current = neighbour;
                        improved = true;
                    }
                }
            }
            if !improved {
                return current;
            }
        }
    }

    /// Best-first search restricted to one layer.
    fn search_layer(
        &self,
        query: &[f32],
        entry_points: &[usize],
        layer: usize,
        ef: usize,
    ) -> Vec<(f64, usize)> {
        use std::collections::BinaryHeap;

        #[derive(PartialEq)]
        struct Candidate(f64, usize);
        impl Eq for Candidate {}
        impl PartialOrd for Candidate {
            fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
                Some(self.cmp(other))
            }
        }
        impl Ord for Candidate {
            fn cmp(&self, other: &Self) -> std::cmp::Ordering {
                self.0
                    .partial_cmp(&other.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
            }
        }

        let mut visited = vec![false; self.nodes.len()];
        let mut candidates: BinaryHeap<Candidate> = BinaryHeap::new();
        let mut results: BinaryHeap<std::cmp::Reverse<Candidate>> = BinaryHeap::new();

        for entry in entry_points {
            if visited[*entry] {
                continue;
            }
            visited[*entry] = true;
            let value = score(self.metric, query, &self.nodes[*entry].vector);
            candidates.push(Candidate(value, *entry));
            results.push(std::cmp::Reverse(Candidate(value, *entry)));
            if results.len() > ef {
                results.pop();
            }
        }

        while let Some(Candidate(best, node)) = candidates.pop() {
            let worst = results
                .peek()
                .map(|std::cmp::Reverse(Candidate(value, _))| *value)
                .unwrap_or(f64::NEG_INFINITY);
            if best < worst && results.len() >= ef {
                break;
            }
            if let Some(neighbours) = self.nodes[node].neighbours.get(layer) {
                for neighbour in neighbours.clone() {
                    if visited[neighbour] {
                        continue;
                    }
                    visited[neighbour] = true;
                    let value = score(self.metric, query, &self.nodes[neighbour].vector);
                    let worst_now = results
                        .peek()
                        .map(|std::cmp::Reverse(Candidate(value, _))| *value)
                        .unwrap_or(f64::NEG_INFINITY);
                    if results.len() < ef || value > worst_now {
                        candidates.push(Candidate(value, neighbour));
                        results.push(std::cmp::Reverse(Candidate(value, neighbour)));
                        if results.len() > ef {
                            results.pop();
                        }
                    }
                }
            }
        }

        let mut collected: Vec<(f64, usize)> = results
            .into_iter()
            .map(|std::cmp::Reverse(Candidate(value, node))| (value, node))
            .collect();
        collected.sort_by(|left, right| {
            right
                .0
                .partial_cmp(&left.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| left.1.cmp(&right.1))
        });
        collected
    }

    fn connect(&mut self, layer: usize, node: usize, candidates: &[(f64, usize)]) {
        let capacity = self.capacity(layer);
        let mut chosen: Vec<usize> = candidates
            .iter()
            .map(|(_, index)| *index)
            .filter(|index| *index != node)
            .take(capacity)
            .collect();
        chosen.dedup();
        self.nodes[node].neighbours[layer] = chosen.clone();
        for neighbour in chosen {
            // A candidate may not have this layer (lower level); never index past
            // its neighbour vector.
            let Some(existing) = self.nodes[neighbour].neighbours.get(layer).cloned() else {
                continue;
            };
            // Work on a copy so reads of `self.nodes` do not conflict with the
            // mutable borrow of the neighbour list.
            let mut list = existing;
            if !list.contains(&node) {
                list.push(node);
            }
            if list.len() > capacity {
                let target = self.nodes[neighbour].vector.clone();
                let mut scored: Vec<(f64, usize)> = list
                    .iter()
                    .map(|index| {
                        (
                            score(self.metric, &target, &self.nodes[*index].vector),
                            *index,
                        )
                    })
                    .collect();
                scored.sort_by(|left, right| {
                    right
                        .0
                        .partial_cmp(&left.0)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                scored.truncate(capacity);
                list = scored.into_iter().map(|(_, index)| index).collect();
            }
            self.nodes[neighbour].neighbours[layer] = list;
        }
    }

    /// Insert or replace a point (replacing keeps the id unique).
    ///
    /// RM-C8: replacing a point re-links it. The old code overwrote the vector
    /// and returned, so the node kept every edge of its old cluster — its
    /// neighbours still pointed at it and it still pointed at them, leaving
    /// the neighbour lists and the vectors contradicting each other (recall
    /// degrades, and a soft-deleted point resurrected into the wrong cluster).
    pub fn insert(
        &mut self,
        id: &str,
        vector: &[f32],
        metadata: Vec<(String, String)>,
    ) -> Result<(), String> {
        if vector.len() != self.dimensions {
            return Err(format!(
                "vector dimension {} != index dimension {}",
                vector.len(),
                self.dimensions
            ));
        }
        if let Some(existing) = self.id_index.get(id).copied() {
            self.detach(existing);
            let level = self.sample_level();
            self.nodes[existing].vector = vector.to_vec();
            self.nodes[existing].metadata = metadata;
            self.nodes[existing].deleted = false;
            self.nodes[existing].level = level;
            self.nodes[existing].neighbours = vec![Vec::new(); level + 1];
            self.link(existing, level, vector);
            return Ok(());
        }

        let level = self.sample_level();
        let index = self.nodes.len();
        self.nodes.push(Node {
            id: id.to_string(),
            vector: vector.to_vec(),
            level,
            neighbours: vec![Vec::new(); level + 1],
            deleted: false,
            metadata,
        });
        self.id_index.insert(id.to_string(), index);
        self.link(index, level, vector);
        Ok(())
    }

    /// Wire `index` into the graph at `level` (the insertion half of
    /// [`Self::insert`], shared with the re-link path).
    fn link(&mut self, index: usize, level: usize, vector: &[f32]) {
        // Start the descent from a point that is NOT the one being linked:
        // using itself as the entry would only ever find itself, and for a
        // re-linked entry point that is a guaranteed empty neighbour list.
        let entry = match self.entry_point {
            Some(entry) if entry != index => Some(entry),
            _ => self
                .nodes
                .iter()
                .enumerate()
                .find(|(slot, node)| *slot != index && !node.deleted)
                .map(|(slot, _)| slot),
        };
        let Some(entry) = entry else {
            // The only live point: it is its own entry point.
            self.entry_point = Some(index);
            self.max_level = level;
            return;
        };

        let mut current = entry;
        // Descend from the top to just above the new node's level. The start
        // layer is bounded by the entry node's own layers: a re-linked entry
        // point may have a different level than `max_level` records.
        let entry_top = self.nodes[entry].neighbours.len().saturating_sub(1);
        let mut layer = self.max_level.min(entry_top);
        while layer > level {
            current = self.greedy(vector, current, layer);
            layer -= 1;
        }
        // Build connections from min(level, entry_top) down to 0.
        let top = level.min(entry_top);
        for layer in (0..=top).rev() {
            let candidates =
                self.search_layer(vector, &[current], layer, self.config.ef_construction);
            self.connect(layer, index, &candidates);
            // Continue from the best candidate that actually has the next layer.
            if let Some((_, best)) = candidates
                .iter()
                .find(|(_, candidate)| self.nodes[*candidate].neighbours.len() > layer)
            {
                current = *best;
            }
        }
        // A node that reaches above the current maximum becomes the new entry
        // point: the graph's top layers are only reachable from it.
        if level > self.max_level || self.entry_point == Some(index) {
            self.entry_point = Some(index);
            self.max_level = self.max_level.max(level);
        }
    }

    /// Remove every edge touching `index` (both directions) so the point can
    /// be re-linked from scratch without leaving a stale neighbour reference.
    fn detach(&mut self, index: usize) {
        let layers = self.nodes[index].neighbours.len();
        for layer in 0..layers {
            let neighbours = std::mem::take(&mut self.nodes[index].neighbours[layer]);
            for neighbour in neighbours {
                if let Some(list) = self.nodes[neighbour].neighbours.get_mut(layer) {
                    list.retain(|candidate| *candidate != index);
                }
            }
        }
    }

    /// Tombstone a point; it stops appearing in results but keeps its edges.
    pub fn delete(&mut self, id: &str) -> bool {
        match self.id_index.get(id).copied() {
            Some(slot) => {
                self.nodes[slot].deleted = true;
                true
            }
            None => false,
        }
    }

    /// k-NN search with optional metadata filter.
    pub fn search(
        &self,
        query: &[f32],
        k: usize,
        filter: Option<&[(String, String)]>,
    ) -> Result<Vec<HnswHit>, String> {
        if query.len() != self.dimensions {
            return Err(format!(
                "query dimension {} != index dimension {}",
                query.len(),
                self.dimensions
            ));
        }
        if k == 0 {
            return Err("k must be >= 1".into());
        }
        let Some(entry) = self.entry_point else {
            return Ok(Vec::new());
        };
        let mut current = entry;
        let mut layer = self.max_level;
        while layer > 0 {
            current = self.greedy(query, current, layer);
            layer -= 1;
        }
        let ef = self.config.ef_search.max(k);
        let candidates = self.search_layer(query, &[current], 0, ef);
        let mut hits: Vec<HnswHit> = candidates
            .into_iter()
            .filter(|(_, index)| !self.nodes[*index].deleted)
            .filter(|(_, index)| match filter {
                Some(required) => required.iter().all(|(key, value)| {
                    self.nodes[*index]
                        .metadata
                        .contains(&(key.clone(), value.clone()))
                }),
                None => true,
            })
            .map(|(value, index)| HnswHit {
                id: self.nodes[index].id.clone(),
                score: value,
                metadata: self.nodes[index].metadata.clone(),
            })
            .collect();
        hits.truncate(k);
        Ok(hits)
    }
    // -- persistence ----------------------------------------------------------

    /// Serialize the index to a byte vector (for file storage or transport).
    pub fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        // Header: all integers are written as little-endian u32/u64 explicitly.
        (self.config.m as u32)
            .to_le_bytes()
            .iter()
            .for_each(|b| out.push(*b));
        (self.config.m0 as u32)
            .to_le_bytes()
            .iter()
            .for_each(|b| out.push(*b));
        (self.config.ef_construction as u32)
            .to_le_bytes()
            .iter()
            .for_each(|b| out.push(*b));
        (self.config.ef_search as u32)
            .to_le_bytes()
            .iter()
            .for_each(|b| out.push(*b));
        self.config
            .seed
            .to_le_bytes()
            .iter()
            .for_each(|b| out.push(*b));
        let metric_byte: u8 = match self.metric {
            Metric::Cosine => 0,
            Metric::Dot => 1,
            Metric::L2 => 2,
        };
        out.push(metric_byte);
        (self.dimensions as u32)
            .to_le_bytes()
            .iter()
            .for_each(|b| out.push(*b));
        // Use usize::MAX as the sentinel for None (a real index can never reach that).
        let ep: u64 = match self.entry_point {
            Some(v) => v as u64,
            None => u64::MAX,
        };
        ep.to_le_bytes().iter().for_each(|b| out.push(*b));
        (self.max_level as u32)
            .to_le_bytes()
            .iter()
            .for_each(|b| out.push(*b));
        self.rng_state
            .to_le_bytes()
            .iter()
            .for_each(|b| out.push(*b));
        // Node count.
        (self.nodes.len() as u32)
            .to_le_bytes()
            .iter()
            .for_each(|b| out.push(*b));
        // Each node.
        for node in &self.nodes {
            (node.id.len() as u32)
                .to_le_bytes()
                .iter()
                .for_each(|b| out.push(*b));
            out.extend_from_slice(node.id.as_bytes());
            (node.level as u32)
                .to_le_bytes()
                .iter()
                .for_each(|b| out.push(*b));
            out.push(if node.deleted { 1 } else { 0 });
            (node.vector.len() as u32)
                .to_le_bytes()
                .iter()
                .for_each(|b| out.push(*b));
            for value in &node.vector {
                out.extend_from_slice(&value.to_le_bytes());
            }
            (node.neighbours.len() as u32)
                .to_le_bytes()
                .iter()
                .for_each(|b| out.push(*b));
            for layer in &node.neighbours {
                (layer.len() as u32)
                    .to_le_bytes()
                    .iter()
                    .for_each(|b| out.push(*b));
                for index in layer {
                    (*index as u32)
                        .to_le_bytes()
                        .iter()
                        .for_each(|b| out.push(*b));
                }
            }
            (node.metadata.len() as u32)
                .to_le_bytes()
                .iter()
                .for_each(|b| out.push(*b));
            for (key, value) in &node.metadata {
                (key.len() as u32)
                    .to_le_bytes()
                    .iter()
                    .for_each(|b| out.push(*b));
                out.extend_from_slice(key.as_bytes());
                (value.len() as u32)
                    .to_le_bytes()
                    .iter()
                    .for_each(|b| out.push(*b));
                out.extend_from_slice(value.as_bytes());
            }
        }
        out
    }

    /// Deserialize an index from bytes produced by [`Hnsw::save`].
    ///
    /// Every read is bounds-checked and every decoded index is validated
    /// against the decoded node count: a truncated or corrupt buffer is an
    /// `Err`, never a panic or an out-of-range reference.
    pub fn load(data: &[u8]) -> Result<Self, String> {
        fn need(data: &[u8], pos: usize, len: usize) -> Result<(), String> {
            match pos.checked_add(len) {
                Some(end) if end <= data.len() => Ok(()),
                _ => Err("truncated HNSW data".into()),
            }
        }
        fn read_u32(data: &[u8], pos: &mut usize) -> Result<u32, String> {
            need(data, *pos, 4)?;
            let value =
                u32::from_le_bytes([data[*pos], data[*pos + 1], data[*pos + 2], data[*pos + 3]]);
            *pos += 4;
            Ok(value)
        }
        fn read_u64(data: &[u8], pos: &mut usize) -> Result<u64, String> {
            need(data, *pos, 8)?;
            let value = u64::from_le_bytes([
                data[*pos],
                data[*pos + 1],
                data[*pos + 2],
                data[*pos + 3],
                data[*pos + 4],
                data[*pos + 5],
                data[*pos + 6],
                data[*pos + 7],
            ]);
            *pos += 8;
            Ok(value)
        }
        fn read_string(data: &[u8], pos: &mut usize) -> Result<String, String> {
            let len = read_u32(data, pos)? as usize;
            need(data, *pos, len)?;
            let s = String::from_utf8_lossy(&data[*pos..*pos + len]).into_owned();
            *pos += len;
            Ok(s)
        }

        let mut pos = 0usize;
        let m = read_u32(data, &mut pos)? as usize;
        let m0 = read_u32(data, &mut pos)? as usize;
        let ef_construction = read_u32(data, &mut pos)? as usize;
        let ef_search = read_u32(data, &mut pos)? as usize;
        let seed = read_u64(data, &mut pos)?;
        need(data, pos, 1)?;
        let metric_byte = data[pos];
        pos += 1;
        let metric = match metric_byte {
            0 => Metric::Cosine,
            1 => Metric::Dot,
            2 => Metric::L2,
            _ => return Err(format!("unknown metric byte {metric_byte}")),
        };
        let dimensions = read_u32(data, &mut pos)? as usize;
        let entry_point_raw = read_u64(data, &mut pos)?;
        let entry_point = if entry_point_raw == u64::MAX {
            None
        } else {
            Some(entry_point_raw as usize)
        };
        let max_level = read_u32(data, &mut pos)? as usize;
        let rng_state = read_u64(data, &mut pos)?;
        let node_count = read_u32(data, &mut pos)? as usize;

        let config = HnswConfig {
            m,
            m0,
            ef_construction,
            ef_search,
            seed,
        };
        config.validate()?;
        if dimensions == 0 {
            return Err("decoded index has zero dimensions".into());
        }
        // A node is at least 13 bytes on the wire: a count larger than the
        // buffer cannot be honest, and pre-allocating it would be a DoS.
        if node_count > data.len() {
            return Err("declared node count exceeds the buffer".into());
        }

        let mut nodes: Vec<Node> = Vec::with_capacity(node_count);
        for _ in 0..node_count {
            let id = read_string(data, &mut pos)?;
            let level = read_u32(data, &mut pos)? as usize;
            need(data, pos, 1)?;
            let deleted = data[pos] == 1;
            pos += 1;
            let vec_len = read_u32(data, &mut pos)? as usize;
            if vec_len != dimensions {
                return Err(format!(
                    "node {id}: vector dimension {vec_len} != index dimension {dimensions}"
                ));
            }
            need(data, pos, vec_len.saturating_mul(4))?;
            let mut vector = Vec::with_capacity(vec_len);
            for _ in 0..vec_len {
                let value =
                    f32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
                pos += 4;
                vector.push(value);
            }
            let layer_count = read_u32(data, &mut pos)? as usize;
            if layer_count == 0 || layer_count > max_level.saturating_add(1) {
                return Err(format!(
                    "node {id}: {layer_count} neighbour layers is out of range"
                ));
            }
            let mut neighbours = Vec::with_capacity(layer_count);
            for _ in 0..layer_count {
                let list_len = read_u32(data, &mut pos)? as usize;
                need(data, pos, list_len.saturating_mul(4))?;
                let mut list = Vec::with_capacity(list_len);
                for _ in 0..list_len {
                    let index = read_u32(data, &mut pos)? as usize;
                    if index >= node_count {
                        return Err(format!(
                            "node {id}: neighbour index {index} is out of range"
                        ));
                    }
                    list.push(index);
                }
                neighbours.push(list);
            }
            let meta_count = read_u32(data, &mut pos)? as usize;
            let mut metadata = Vec::with_capacity(meta_count);
            for _ in 0..meta_count {
                let key = read_string(data, &mut pos)?;
                let value = read_string(data, &mut pos)?;
                metadata.push((key, value));
            }
            nodes.push(Node {
                id,
                vector,
                level,
                neighbours,
                deleted,
                metadata,
            });
        }
        if let Some(entry) = entry_point {
            if entry >= node_count {
                return Err(format!(
                    "entry point index {entry} is out of range (node count {node_count})"
                ));
            }
        }
        // RM-F5: the id → slot map is derived state — rebuild it on load, and
        // refuse a payload that carries one id twice.
        let mut id_index: HashMap<String, usize> = HashMap::with_capacity(nodes.len());
        for (slot, node) in nodes.iter().enumerate() {
            if id_index.insert(node.id.clone(), slot).is_some() {
                return Err(format!("duplicate id `{}` in the index", node.id));
            }
        }

        Ok(Self {
            config,
            metric,
            dimensions,
            nodes,
            id_index,
            entry_point,
            max_level,
            rng_state,
        })
    }

    /// Number of points including tombstones (diagnostics).
    pub fn total_points(&self) -> usize {
        self.nodes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deterministic_vector(seed: u64, dimensions: usize) -> Vec<f32> {
        let mut state = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (0..dimensions)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let unit = (state >> 11) as f64 / (1u64 << 53) as f64;
                (unit * 2.0 - 1.0) as f32
            })
            .collect()
    }

    #[test]
    fn rejects_bad_parameters() {
        let no_neighbours = HnswConfig {
            m: 0,
            ..HnswConfig::default()
        };
        assert!(Hnsw::new(no_neighbours, Metric::Cosine, 4).is_err());

        let tiny_ef = HnswConfig {
            ef_construction: 1,
            ..HnswConfig::default()
        };
        assert!(Hnsw::new(tiny_ef, Metric::Cosine, 4).is_err());

        assert!(Hnsw::new(HnswConfig::default(), Metric::Cosine, 0).is_err());
        assert!(Hnsw::new(HnswConfig::default(), Metric::Cosine, 4).is_ok());
    }

    #[test]
    fn defaults_match_the_spec_profile() {
        let config = HnswConfig::default();
        assert_eq!(config.m, 16);
        assert_eq!(config.ef_construction, 200);
        assert_eq!(config.ef_search, 64);
    }

    #[test]
    fn finds_the_exact_nearest_neighbour_on_a_small_set() {
        let mut index = Hnsw::new(HnswConfig::default(), Metric::Cosine, 8).unwrap();
        let vectors: Vec<Vec<f32>> = (0..40).map(|i| deterministic_vector(i, 8)).collect();
        for (i, vector) in vectors.iter().enumerate() {
            index.insert(&format!("v{i}"), vector, Vec::new()).unwrap();
        }
        assert_eq!(index.len(), 40);

        let query = &vectors[7];
        let hits = index.search(query, 1, None).unwrap();
        assert_eq!(hits[0].id, "v7", "the point itself must be the closest");
        assert!((hits[0].score - 1.0).abs() < 1e-5);
    }

    #[test]
    fn recall_is_high_against_brute_force() {
        let dimensions = 8;
        let count = 240;
        let mut index = Hnsw::new(HnswConfig::default(), Metric::Cosine, dimensions).unwrap();
        let vectors: Vec<Vec<f32>> = (0..count)
            .map(|i| deterministic_vector(i * 31 + 5, dimensions))
            .collect();
        for (i, vector) in vectors.iter().enumerate() {
            index.insert(&format!("v{i}"), vector, Vec::new()).unwrap();
        }

        let mut total_expected = 0usize;
        let mut total_found = 0usize;
        for probe in 0..20u64 {
            let query = deterministic_vector(probe * 977 + 13, dimensions);
            let mut brute: Vec<(f64, usize)> = vectors
                .iter()
                .enumerate()
                .map(|(i, vector)| (score(Metric::Cosine, &query, vector), i))
                .collect();
            brute.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
            let expected: Vec<usize> = brute.iter().take(10).map(|(_, i)| *i).collect();

            let hits = index.search(&query, 10, None).unwrap();
            let found: Vec<usize> = hits
                .iter()
                .map(|hit| hit.id.trim_start_matches('v').parse::<usize>().unwrap())
                .collect();
            total_expected += expected.len();
            total_found += expected.iter().filter(|i| found.contains(i)).count();
        }
        let recall = total_found as f64 / total_expected as f64;
        assert!(recall >= 0.90, "recall@10 was {recall}");
    }

    #[test]
    fn deleted_points_disappear_without_breaking_search() {
        let mut index = Hnsw::new(HnswConfig::default(), Metric::Cosine, 4).unwrap();
        for i in 0..30 {
            index
                .insert(&format!("v{i}"), &deterministic_vector(i, 4), Vec::new())
                .unwrap();
        }
        let query = deterministic_vector(5, 4);
        let before = index.search(&query, 3, None).unwrap();
        assert_eq!(before[0].id, "v5");

        assert!(index.delete("v5"));
        assert_eq!(index.len(), 29);
        let after = index.search(&query, 3, None).unwrap();
        assert!(!after.iter().any(|hit| hit.id == "v5"));
        assert!(!after.is_empty(), "other points remain reachable");
        assert!(!index.delete("missing"));
    }

    #[test]
    fn metadata_filter_is_applied_after_search() {
        let mut index = Hnsw::new(HnswConfig::default(), Metric::Cosine, 4).unwrap();
        for i in 0..20 {
            let language = if i % 2 == 0 { "en" } else { "zh" };
            index
                .insert(
                    &format!("v{i}"),
                    &deterministic_vector(i, 4),
                    vec![("lang".to_string(), language.to_string())],
                )
                .unwrap();
        }
        let filter = vec![("lang".to_string(), "zh".to_string())];
        let hits = index
            .search(&deterministic_vector(0, 4), 5, Some(&filter))
            .unwrap();
        assert!(!hits.is_empty());
        assert!(hits
            .iter()
            .all(|hit| hit.metadata.iter().any(|(k, v)| k == "lang" && v == "zh")));
    }

    #[test]
    fn dimension_and_k_are_validated() {
        let mut index = Hnsw::new(HnswConfig::default(), Metric::Cosine, 4).unwrap();
        assert!(index.insert("v0", &[0.0; 3], Vec::new()).is_err());
        index
            .insert("v0", &[1.0, 0.0, 0.0, 0.0], Vec::new())
            .unwrap();
        assert!(index.search(&[0.0; 3], 1, None).is_err());
        assert!(index.search(&[1.0, 0.0, 0.0, 0.0], 0, None).is_err());
    }

    #[test]
    fn reinserting_the_same_id_replaces_the_vector() {
        let mut index = Hnsw::new(HnswConfig::default(), Metric::Cosine, 4).unwrap();
        index
            .insert("v0", &[1.0, 0.0, 0.0, 0.0], vec![("v".into(), "1".into())])
            .unwrap();
        index
            .insert("v0", &[0.0, 1.0, 0.0, 0.0], vec![("v".into(), "2".into())])
            .unwrap();
        assert_eq!(index.len(), 1, "ids stay unique");
        let hits = index.search(&[0.0, 1.0, 0.0, 0.0], 1, None).unwrap();
        assert_eq!(hits[0].id, "v0");
        assert_eq!(hits[0].metadata, vec![("v".to_string(), "2".to_string())]);
    }

    #[test]
    fn l2_index_ranks_by_negated_distance() {
        let mut index = Hnsw::new(HnswConfig::default(), Metric::L2, 2).unwrap();
        index.insert("near", &[0.1, 0.0], Vec::new()).unwrap();
        index.insert("far", &[9.0, 0.0], Vec::new()).unwrap();
        let hits = index.search(&[0.0, 0.0], 2, None).unwrap();
        assert_eq!(hits[0].id, "near");
        assert!(
            hits[0].score > hits[1].score,
            "closer means a higher negation"
        );
    }

    #[test]
    fn empty_index_returns_no_hits() {
        let index = Hnsw::new(HnswConfig::default(), Metric::Cosine, 4).unwrap();
        assert!(index.is_empty());
        assert!(index
            .search(&[1.0, 0.0, 0.0, 0.0], 3, None)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn build_is_deterministic_for_the_same_insertion_order() {
        let build = || {
            let mut index = Hnsw::new(HnswConfig::default(), Metric::Cosine, 6).unwrap();
            for i in 0..50 {
                index
                    .insert(&format!("v{i}"), &deterministic_vector(i, 6), Vec::new())
                    .unwrap();
            }
            index
                .search(&deterministic_vector(11, 6), 5, None)
                .unwrap()
                .into_iter()
                .map(|hit| hit.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(build(), build(), "same seed and order => same results");
    }

    #[test]
    fn save_load_roundtrip_preserves_search_results() {
        let mut index = Hnsw::new(HnswConfig::default(), Metric::Cosine, 8).unwrap();
        let vectors: Vec<Vec<f32>> = (0..50).map(|i| deterministic_vector(i, 8)).collect();
        for (i, vector) in vectors.iter().enumerate() {
            index
                .insert(
                    &format!("v{i}"),
                    vector,
                    vec![(
                        "kind".to_string(),
                        if i % 2 == 0 { "semantic" } else { "episodic" }.to_string(),
                    )],
                )
                .unwrap();
        }
        // Delete one point before saving.
        assert!(index.delete("v7"));

        // Save and reload.
        let bytes = index.save();
        let loaded = Hnsw::load(&bytes).unwrap();
        assert_eq!(loaded.len(), index.len());
        assert_eq!(loaded.total_points(), index.total_points());

        // Search results must match.
        let query = deterministic_vector(3, 8);
        let original_hits = index.search(&query, 5, None).unwrap();
        let loaded_hits = loaded.search(&query, 5, None).unwrap();
        assert_eq!(original_hits.len(), loaded_hits.len());
        for (a, b) in original_hits.iter().zip(loaded_hits.iter()) {
            assert_eq!(a.id, b.id);
            assert!((a.score - b.score).abs() < 1e-9);
        }

        // The deleted point must still be absent.
        assert!(!loaded_hits.iter().any(|h| h.id == "v7"));
    }

    #[test]
    fn a_node_above_the_max_level_becomes_the_entry_point() {
        let mut index = Hnsw::new(HnswConfig::default(), Metric::Cosine, 4).unwrap();
        let mut promoted = false;
        for i in 0..600 {
            let before = index.max_level();
            index
                .insert(&format!("n{i}"), &deterministic_vector(i, 4), Vec::new())
                .unwrap();
            if index.max_level() > before {
                promoted = true;
                let entry = index.entry_point.expect("entry point");
                assert_eq!(
                    index.nodes[entry].level,
                    index.max_level(),
                    "the entry point must be a node at the maximum level"
                );
            }
        }
        assert!(promoted, "some insertion must raise the maximum level");
        let entry = index.entry_point.expect("entry point");
        assert_eq!(index.nodes[entry].level, index.max_level());
    }

    #[test]
    fn load_rejects_a_truncated_buffer_without_panicking() {
        let mut index = Hnsw::new(HnswConfig::default(), Metric::Cosine, 4).unwrap();
        for i in 0..10 {
            index
                .insert(&format!("v{i}"), &deterministic_vector(i, 4), Vec::new())
                .unwrap();
        }
        let bytes = index.save();
        assert!(Hnsw::load(&bytes).is_ok());
        for cut in [0usize, 1, 20, 56, 57, bytes.len() / 2, bytes.len() - 1] {
            assert!(
                Hnsw::load(&bytes[..cut]).is_err(),
                "a buffer cut at {cut} of {} must be refused",
                bytes.len()
            );
        }
    }

    // ---- RM-C8 / RM-F5: the update path and the id → slot map ----

    /// Positive: a point moved from one cluster to another is re-linked into
    /// the new cluster and found by a query there.
    #[test]
    fn moving_a_point_to_another_cluster_relinks_it() {
        let mut index = Hnsw::new(HnswConfig::default(), Metric::Cosine, 2).unwrap();
        for n in 0..8 {
            // Offset from the axis so no cluster member is an exact copy of
            // the query (a tie would let the id tie-break win).
            let step = 0.1 + 0.01 * n as f32;
            index
                .insert(&format!("a-{n}"), &[1.0, step], Vec::new())
                .unwrap();
            index
                .insert(&format!("b-{n}"), &[step, 1.0], Vec::new())
                .unwrap();
        }
        // The point starts in cluster A …
        index.insert("mover", &[1.0, 0.0], Vec::new()).unwrap();
        assert_eq!(
            index.search(&[1.0, 0.0], 1, None).unwrap()[0].id,
            "mover",
            "the point is the nearest to cluster A before the move"
        );

        // … and moves to cluster B.
        index.insert("mover", &[0.0, 1.0], Vec::new()).unwrap();
        assert_eq!(
            index.len(),
            17,
            "the id stays unique — the update is not a second slot"
        );
        assert_eq!(
            index.vector("mover"),
            Some([0.0f32, 1.0].as_slice()),
            "the stored vector is the new one"
        );
        let hits = index.search(&[0.0, 1.0], 3, None).unwrap();
        assert!(
            hits.iter().any(|hit| hit.id == "mover"),
            "a query in the new cluster finds the moved point: {hits:?}"
        );
        // The old cluster's best match is no longer the moved point.
        let near_a = index.search(&[1.0, 0.0], 1, None).unwrap();
        assert_ne!(
            near_a[0].id, "mover",
            "the point no longer belongs to the old cluster"
        );
    }

    /// Negative: re-inserting the same vector for the same id is idempotent —
    /// the node count and the result set do not change.
    #[test]
    fn reinserting_the_same_point_is_idempotent() {
        let mut index = Hnsw::new(HnswConfig::default(), Metric::Cosine, 4).unwrap();
        let vector = deterministic_vector(7, 4);
        index.insert("same", &vector, Vec::new()).unwrap();
        let before = index.total_points();
        let hits_before = index.search(&vector, 5, None).unwrap();

        index.insert("same", &vector, Vec::new()).unwrap();
        assert_eq!(index.total_points(), before, "no second slot");
        assert_eq!(index.len(), 1, "one live point");
        let hits_after = index.search(&vector, 5, None).unwrap();
        assert_eq!(
            hits_before.len(),
            hits_after.len(),
            "the result set is unchanged"
        );
        assert_eq!(hits_after[0].id, "same");
    }

    /// Failure: a dimension mismatch is still refused — and the existing point
    /// is left as it was.
    #[test]
    fn a_dimension_mismatch_on_update_is_refused() {
        let mut index = Hnsw::new(HnswConfig::default(), Metric::Cosine, 4).unwrap();
        let vector = deterministic_vector(3, 4);
        index.insert("v", &vector, Vec::new()).unwrap();
        assert!(index.insert("v", &[1.0, 2.0], Vec::new()).is_err());
        assert_eq!(
            index.vector("v"),
            Some(vector.as_slice()),
            "a refused update leaves the stored vector intact"
        );
    }

    /// RM-F5: the id → slot map answers every lookup the linear scan did, and
    /// a tombstoned id has no live vector.
    #[test]
    fn the_id_index_answers_like_a_linear_scan() {
        let mut index = Hnsw::new(HnswConfig::default(), Metric::Cosine, 4).unwrap();
        let ids: Vec<String> = (0..25).map(|n| format!("id-{n}")).collect();
        for (n, id) in ids.iter().enumerate() {
            index
                .insert(id, &deterministic_vector(n as u64, 4), Vec::new())
                .unwrap();
        }
        for id in ids.iter() {
            let linear = index.nodes.iter().find(|node| node.id == *id);
            assert_eq!(
                index.level_of(id),
                linear.map(|node| node.level),
                "level_of({id})"
            );
            assert_eq!(
                index.vector(id),
                linear
                    .filter(|node| !node.deleted)
                    .map(|node| node.vector.as_slice()),
                "vector({id})"
            );
        }
        assert_eq!(index.level_of("absent"), None);
        assert_eq!(index.vector("absent"), None);

        // A deleted point keeps its slot (tombstone) but is no longer live.
        assert!(index.delete(&ids[3]));
        assert_eq!(index.vector(&ids[3]), None);
        assert_eq!(index.len(), 24, "the tombstone is not counted as live");
        assert!(!index.delete("absent"), "an unknown id is not deleted");
        // And it comes back through the update path when re-inserted.
        index
            .insert(&ids[3], &deterministic_vector(99, 4), Vec::new())
            .unwrap();
        assert!(index.vector(&ids[3]).is_some());
        assert_eq!(index.len(), 25);
    }

    /// RM-F5: the id map survives a save/load round trip, and a payload that
    /// carries one id twice is refused.
    #[test]
    fn the_id_index_is_rebuilt_on_load() {
        let mut index = Hnsw::new(HnswConfig::default(), Metric::Cosine, 4).unwrap();
        for n in 0..6 {
            index
                .insert(
                    &format!("r-{n}"),
                    &deterministic_vector(n as u64, 4),
                    Vec::new(),
                )
                .unwrap();
        }
        let bytes = index.save();
        let loaded = Hnsw::load(&bytes).expect("load");
        for n in 0..6 {
            let id = format!("r-{n}");
            assert!(loaded.vector(&id).is_some(), "{id} is findable after load");
            assert!(loaded.level_of(&id).is_some());
        }
    }
}
