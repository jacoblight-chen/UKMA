//! `VectorPort` for the MySQL canonical adapter (profile C's SQL alternative).
//!
//! MySQL 8 has no native vector type and no ANN index, so the search is an
//! exact brute-force scan computed in-process over the stored float arrays —
//! the same honesty the SQLite adapter states for its vector store: no ANN
//! approximation, and the metric comes from the declared profile. The scan is
//! scope- and profile-bounded (the primary key leads with both), vectors are
//! stored as the store's own JSON float arrays, and metadata filtering is a
//! strict subset match on the JSON object.

use std::collections::BTreeMap;

use mysql::prelude::*;
use storage_ports::{
    EmbeddingProfile, Metric, PortResult, StorageError, VectorHit, VectorItem, VectorPort,
};
use ukma_contracts::ScopeRef;

use super::{MySqlValue, MysqlStore};

fn metric_label(metric: Metric) -> String {
    match metric {
        Metric::Cosine => "cosine".to_string(),
        Metric::Dot => "dot".to_string(),
        Metric::L2 => "l2".to_string(),
    }
}

fn metric_from(label: &str) -> Metric {
    match label {
        "dot" => Metric::Dot,
        "l2" => Metric::L2,
        _ => Metric::Cosine,
    }
}

fn bytes(value: &str) -> MySqlValue {
    MySqlValue::Bytes(value.as_bytes().to_vec())
}

/// The score of `item` against `query` under the profile's metric. The
/// semantics mirror the PostgreSQL adapter exactly (cosine similarity in
/// [-1, 1], raw dot product, Euclidean **distance** for L2), so a hit's score
/// is comparable in direction across backends even though the ranking engine
/// differs.
fn score_of(metric: Metric, item: &[f32], query: &[f32]) -> f64 {
    match metric {
        Metric::Cosine => {
            let dot: f64 = item
                .iter()
                .zip(query)
                .map(|(a, b)| (*a as f64) * (*b as f64))
                .sum();
            let norm_a: f64 = item.iter().map(|a| (*a as f64) * (*a as f64)).sum();
            let norm_b: f64 = query.iter().map(|b| (*b as f64) * (*b as f64)).sum();
            let denominator = norm_a.sqrt() * norm_b.sqrt();
            if denominator == 0.0 {
                0.0
            } else {
                dot / denominator
            }
        }
        Metric::Dot => item
            .iter()
            .zip(query)
            .map(|(a, b)| (*a as f64) * (*b as f64))
            .sum(),
        Metric::L2 => {
            let sum: f64 = item
                .iter()
                .zip(query)
                .map(|(a, b)| {
                    let delta = *a as f64 - *b as f64;
                    delta * delta
                })
                .sum();
            sum.sqrt()
        }
    }
}

/// The metadata of an item matches the filter when every filter pair is
/// present with the same value (strict subset semantics, as the port states).
fn metadata_matches(metadata: &serde_json::Value, filter: &BTreeMap<String, String>) -> bool {
    let Some(object) = metadata.as_object() else {
        return false;
    };
    filter.iter().all(|(key, value)| {
        object
            .get(key)
            .and_then(serde_json::Value::as_str)
            .is_some_and(|stored| stored == value)
    })
}

impl VectorPort for MysqlStore {
    fn declare_profile(&self, scope: &ScopeRef, profile: &EmbeddingProfile) -> PortResult<()> {
        super::validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| super::lock_error())?;
        let rows = super::query_rows(
            &mut client,
            "SELECT dimension FROM vector_profile WHERE scope = ? AND profile_id = ?",
            vec![bytes(&super::scope_key(scope)), bytes(&profile.profile_id)],
        )?;
        if let Some(row) = rows.first() {
            let stored = super::unsigned(
                row.first().ok_or_else(|| {
                    StorageError::Internal("vector_profile dimension column is missing".into())
                })?,
                "vector_profile.dimension",
            )?;
            if stored as usize != profile.dimension {
                return Err(StorageError::ModelProfileMismatch {
                    detail: format!(
                        "profile `{}` is stored with dimension {stored}, not {}",
                        profile.profile_id, profile.dimension
                    ),
                });
            }
        }
        client
            .exec_drop(
                "INSERT INTO vector_profile
             (scope, profile_id, model_id, model_revision, dimension, metric, normalization)
             VALUES (?, ?, ?, ?, ?, ?, ?)
             ON DUPLICATE KEY UPDATE model_id = VALUES(model_id),
               model_revision = VALUES(model_revision), metric = VALUES(metric),
               normalization = VALUES(normalization)",
                (
                    super::scope_key(scope).as_str(),
                    profile.profile_id.as_str(),
                    profile.model_id.as_str(),
                    profile.model_revision.as_str(),
                    profile.dimension as i32,
                    metric_label(profile.metric).as_str(),
                    profile.normalization.as_str(),
                ),
            )
            .map_err(super::to_internal)?;
        Ok(())
    }

    fn profile(&self, scope: &ScopeRef, profile_id: &str) -> PortResult<Option<EmbeddingProfile>> {
        super::validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| super::lock_error())?;
        let rows = super::query_rows(
            &mut client,
            "SELECT model_id, model_revision, dimension, metric, normalization
             FROM vector_profile WHERE scope = ? AND profile_id = ?",
            vec![bytes(&super::scope_key(scope)), bytes(profile_id)],
        )?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        Ok(Some(EmbeddingProfile {
            profile_id: profile_id.to_string(),
            model_id: super::mysql_text(&row[0])?,
            model_revision: super::mysql_text(&row[1])?,
            dimension: super::unsigned(&row[2], "vector_profile.dimension")? as usize,
            metric: metric_from(&super::mysql_text(&row[3])?),
            normalization: super::mysql_text(&row[4])?,
        }))
    }

    fn upsert(&self, scope: &ScopeRef, profile_id: &str, items: &[VectorItem]) -> PortResult<()> {
        super::validate_scope(scope)?;
        let profile =
            self.profile(scope, profile_id)?
                .ok_or_else(|| StorageError::ModelProfileMismatch {
                    detail: format!("profile `{profile_id}` is not declared"),
                })?;
        for item in items {
            if item.vector.len() != profile.dimension {
                return Err(StorageError::ModelProfileMismatch {
                    detail: format!(
                        "item `{}` has dimension {}, profile expects {}",
                        item.id,
                        item.vector.len(),
                        profile.dimension
                    ),
                });
            }
        }
        self.transaction(move |client| {
            for item in items {
                let vector = serde_json::to_string(&item.vector)
                    .map_err(|e| StorageError::Internal(format!("vector serialization: {e}")))?;
                let metadata = serde_json::to_string(&item.metadata)
                    .map_err(|e| StorageError::Internal(format!("metadata serialization: {e}")))?;
                client.exec_drop(
                    "INSERT INTO vector_item (scope, profile_id, id, revision, vector, metadata)
                     VALUES (?, ?, ?, ?, ?, ?)
                     ON DUPLICATE KEY UPDATE revision = VALUES(revision),
                       vector = VALUES(vector), metadata = VALUES(metadata)",
                    (
                        super::scope_key(scope).as_str(),
                        profile_id,
                        item.id.as_str(),
                        item.revision.as_str(),
                        vector.as_str(),
                        metadata.as_str(),
                    ),
                )
                .map_err(super::to_internal)?;
            }
            Ok(())
        })
    }

    fn delete(&self, scope: &ScopeRef, profile_id: &str, id: &str) -> PortResult<()> {
        super::validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| super::lock_error())?;
        client
            .exec_drop(
                "DELETE FROM vector_item WHERE scope = ? AND profile_id = ? AND id = ?",
                (super::scope_key(scope).as_str(), profile_id, id),
            )
            .map_err(super::to_internal)?;
        Ok(())
    }

    fn search(
        &self,
        scope: &ScopeRef,
        profile_id: &str,
        query: &[f32],
        k: usize,
        filter: Option<&BTreeMap<String, String>>,
    ) -> PortResult<Vec<VectorHit>> {
        super::validate_scope(scope)?;
        let profile =
            self.profile(scope, profile_id)?
                .ok_or_else(|| StorageError::ModelProfileMismatch {
                    detail: format!("profile `{profile_id}` is not declared"),
                })?;
        if query.len() != profile.dimension {
            return Err(StorageError::ModelProfileMismatch {
                detail: format!(
                    "query dimension {} does not match profile dimension {}",
                    query.len(),
                    profile.dimension
                ),
            });
        }
        let mut client = self.client.lock().map_err(|_| super::lock_error())?;
        let rows = super::query_rows(
            &mut client,
            "SELECT id, revision, vector, metadata FROM vector_item
             WHERE scope = ? AND profile_id = ?",
            vec![bytes(&super::scope_key(scope)), bytes(profile_id)],
        )?;
        let mut hits: Vec<VectorHit> = Vec::new();
        for row in rows {
            let id = super::mysql_text(&row[0])?;
            let revision = super::mysql_text(&row[1])?;
            let vector_raw = super::mysql_text(&row[2])?;
            let metadata_raw = super::mysql_text(&row[3])?;
            let vector: Vec<f32> = serde_json::from_str(&vector_raw).map_err(|e| {
                StorageError::Internal(format!("vector_item.vector is not JSON: {e}"))
            })?;
            let metadata: serde_json::Value = serde_json::from_str(&metadata_raw).map_err(|e| {
                StorageError::Internal(format!("vector_item.metadata is not JSON: {e}"))
            })?;
            if let Some(filter) = filter {
                if !metadata_matches(&metadata, filter) {
                    continue;
                }
            }
            hits.push(VectorHit {
                id,
                revision,
                score: score_of(profile.metric, &vector, query),
            });
        }
        // Deterministic ordering (the port contract): L2 is a distance
        // (lower is better, ascending), cosine/dot are similarities (descending);
        // ties break on the id so the page is stable.
        match profile.metric {
            Metric::L2 => hits.sort_by(|a, b| {
                a.score
                    .partial_cmp(&b.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.id.cmp(&b.id))
            }),
            _ => hits.sort_by(|a, b| {
                b.score
                    .partial_cmp(&a.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.id.cmp(&b.id))
            }),
        }
        hits.truncate(k);
        Ok(hits)
    }
}
