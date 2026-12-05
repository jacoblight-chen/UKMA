//! Cross-document consistency verification (P4-WP5).

use super::*;

impl DocumentService {
    /// `document.verify_consistency`.
    pub fn verify_consistency(
        &self,
        ctx: &RequestContext,
        request: &VerifyConsistency,
    ) -> Result<ConsistencyReport> {
        self.authorizer.require_scope(ctx, SCOPE_ANALYZE)?;
        if request.max_findings == 0 {
            return Err(DocumentError::InvalidArgument {
                field: "max_findings",
                reason: "must be at least 1".into(),
            });
        }
        let state = self.lock();
        let documents: Vec<&DocIndex> = if request.document_refs.is_empty() {
            state
                .documents
                .values()
                .filter(|index| {
                    index.scope.tenant_id == ctx.scope.tenant_id
                        && index.scope.project_id == ctx.scope.project_id
                        && !index.stale
                })
                .collect()
        } else {
            request
                .document_refs
                .iter()
                .map(|document_id| lookup_document(ctx, &state, document_id))
                .collect::<Result<Vec<_>>>()?
        };

        let mut findings: Vec<ConsistencyFinding> = Vec::new();
        let mut analyzed_refs: Vec<String> = Vec::new();
        let mut skipped_refs: Vec<String> = Vec::new();
        let mut skipped_reasons: Vec<String> = Vec::new();

        for index in &documents {
            analyzed_refs.push(index.document_id.clone());
            // dangling anchors
            for link in &index.links {
                if link.kind == "anchor" {
                    let known = index
                        .anchors
                        .iter()
                        .any(|anchor| link.target == format!("#{}", anchor.anchor));
                    if !known {
                        findings.push(ConsistencyFinding {
                            id: finding_id(&index.document_id, &link.block_id, "missing_reference"),
                            category: ConsistencyCategory::MissingReference,
                            refs: vec![format!("{}#{}", index.document_id, link.block_id)],
                            evidence: vec![link.block_id.clone()],
                            severity: Severity::Error,
                            confidence: Some(95),
                            verification: ValidationState::Unverified,
                        });
                    }
                }
            }
            // unreviewed requirements
            for candidate in index.requirements.values() {
                if candidate.status == RequirementStatus::Candidate {
                    findings.push(ConsistencyFinding {
                        id: finding_id(&index.document_id, &candidate.id, "unverified"),
                        category: ConsistencyCategory::Unverified,
                        refs: vec![candidate.id.clone()],
                        evidence: candidate.extracted_from.clone(),
                        severity: Severity::Info,
                        confidence: Some(candidate.confidence),
                        verification: ValidationState::Unverified,
                    });
                }
                if candidate.text.to_ascii_lowercase().contains("etc.")
                    || candidate.text.to_ascii_lowercase().contains("tbd")
                {
                    findings.push(ConsistencyFinding {
                        id: finding_id(&index.document_id, &candidate.id, "ambiguity"),
                        category: ConsistencyCategory::Ambiguity,
                        refs: vec![candidate.id.clone()],
                        evidence: candidate.extracted_from.clone(),
                        severity: Severity::Warning,
                        confidence: Some(60),
                        verification: ValidationState::Unverified,
                    });
                }
            }
            // contradictory strength for the same normalised subject
            let candidates: Vec<&RequirementCandidate> = index.requirements.values().collect();
            for left in 0..candidates.len() {
                for right in (left + 1)..candidates.len() {
                    let a = candidates[left];
                    let b = candidates[right];
                    if normalised_subject(&a.text) == normalised_subject(&b.text)
                        && a.normative_strength != b.normative_strength
                    {
                        findings.push(ConsistencyFinding {
                            id: finding_id(&index.document_id, &a.id, "contradiction"),
                            category: ConsistencyCategory::Contradiction,
                            refs: vec![a.id.clone(), b.id.clone()],
                            evidence: a.extracted_from.clone(),
                            severity: Severity::Error,
                            confidence: Some(70),
                            verification: ValidationState::Unverified,
                        });
                    }
                }
            }
            if request.compare_code {
                skipped_refs.push(index.document_id.clone());
                skipped_reasons.push(
                    "compare_code needs the code domain; this service has no code index bound"
                        .to_string(),
                );
            }
        }

        findings.sort_by(|left, right| {
            (left.category as u8, &left.id).cmp(&(right.category as u8, &right.id))
        });
        if findings.len() as u32 > request.max_findings {
            return Err(DocumentError::ResourceLimit {
                detail: format!(
                    "consistency produced {} findings, limit is {}",
                    findings.len(),
                    request.max_findings
                ),
            });
        }
        let completeness = if skipped_refs.is_empty() {
            "complete"
        } else {
            "partial"
        };
        let snapshot_id = documents
            .first()
            .map(|index| index.generation.clone())
            .unwrap_or_else(|| "gen-none".to_string());
        Ok(ConsistencyReport {
            findings,
            analyzed_refs,
            skipped_refs,
            skipped_reasons,
            completeness: completeness.to_string(),
            snapshot_id,
        })
    }

    // -- DAPI-12 -------------------------------------------------------------
}
