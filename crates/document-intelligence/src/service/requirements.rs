//! Requirement extraction, review and listing (P4-WP3/WP4).

use super::*;

impl DocumentService {
    /// `document.extract_requirements` — always `candidate`/`unverified`.
    pub fn extract_requirements(
        &self,
        ctx: &RequestContext,
        request: &ExtractRequirements,
    ) -> Result<Page<RequirementCandidate>> {
        self.authorizer.require_scope(ctx, SCOPE_ANALYZE)?;
        request.page.validate()?;
        if request.extractor_profile != EXTRACTOR_PROFILE {
            return Err(DocumentError::ModelUnavailable {
                profile: request.extractor_profile.clone(),
            });
        }
        let state = self.lock();
        let index = lookup_document(ctx, &state, &request.document_id)?;
        let mut candidates: Vec<RequirementCandidate> = index
            .requirements
            .values()
            .filter(|candidate| candidate.status == RequirementStatus::Candidate)
            .cloned()
            .collect();
        if !request.section_refs.is_empty() {
            candidates.retain(|candidate| {
                candidate.extracted_from.iter().any(|evidence| {
                    let block_id = evidence.split('|').next().unwrap_or(evidence);
                    if !request.section_refs.contains(&block_id.to_string()) {
                        return false;
                    }
                    // a section ref also covers its descendants
                    index
                        .block(block_id)
                        .map(|block| {
                            block.id == block_id
                                || index.heading_of(block).map(|heading| heading.id.as_str())
                                    == Some(block_id)
                        })
                        .unwrap_or(false)
                })
            });
        }
        let proposed = candidates.len();
        let document_id = request.document_id.clone();
        let page = build_page(candidates, &request.page)?;
        drop(state);
        // RM-E1: `document.extract_requirements` declares
        // `document.extraction.proposed`. Closed payload, §40.6 — ids and a
        // count only, never a requirement's text.
        self.publish(
            &ctx.scope,
            "document.extraction.proposed",
            &document_id,
            proposed as u64,
            serde_json::json!({
                "document_id": document_id,
                "candidates": proposed,
                "extractor_profile": request.extractor_profile,
            }),
        );
        Ok(page)
    }

    // -- DAPI-08 -------------------------------------------------------------

    /// `document.review_requirement`.
    pub fn review_requirement(
        &self,
        ctx: &RequestContext,
        request: &ReviewRequirement,
    ) -> Result<RequirementReviewResult> {
        self.authorizer.require_scope(ctx, SCOPE_REVIEW)?;
        if request.evidence_ids.is_empty() {
            return Err(DocumentError::EvidenceRequired {
                candidate_id: request.candidate_id.clone(),
            });
        }
        if request.rationale.trim().is_empty() {
            return Err(DocumentError::InvalidArgument {
                field: "rationale",
                reason: "a review needs a rationale".into(),
            });
        }
        let mut state = self.lock();
        let document_id = {
            let index = state
                .documents
                .values()
                .find(|index| index.requirements.contains_key(&request.candidate_id))
                .ok_or_else(|| DocumentError::NotFound {
                    resource: format!("candidate {}", request.candidate_id),
                })?;
            require_same_scope(ctx, &index.scope)?;
            index.document_id.clone()
        };
        let index =
            state
                .documents
                .get_mut(&document_id)
                .ok_or_else(|| DocumentError::NotFound {
                    resource: document_id.clone(),
                })?;
        let candidate = index
            .requirements
            .get(&request.candidate_id)
            .cloned()
            .ok_or_else(|| DocumentError::NotFound {
                resource: format!("candidate {}", request.candidate_id),
            })?;
        if candidate.status != RequirementStatus::Candidate {
            return Err(DocumentError::RequirementStateConflict {
                candidate_id: candidate.id.clone(),
                status: candidate.status,
            });
        }
        if candidate.etag != request.expected_etag {
            return Err(DocumentError::EtagMismatch {
                expected: request.expected_etag.clone(),
                actual: candidate.etag.clone(),
            });
        }
        let (status, verification) = match request.decision {
            ReviewDecision::Approve => (RequirementStatus::Approved, ValidationState::Verified),
            ReviewDecision::Reject => (RequirementStatus::Rejected, ValidationState::Rejected),
        };
        let mut updated = candidate.clone();
        updated.status = status;
        updated.verification = verification;
        updated.etag = format!("\"{}-{}\"", candidate.id, review_tag(status));
        index
            .requirements
            .insert(updated.id.clone(), updated.clone());
        // an approved change needs a new revision: reading is fine, editing is not
        index.etag = format!("{}-rev", index.etag.trim_end_matches('"'));
        let result = RequirementReviewResult {
            requirement: updated.clone(),
            receipt: ChangeReceipt {
                resource_id: updated.id.clone(),
                etag: updated.etag.clone(),
                changed: true,
                events: vec!["document.requirement.reviewed".to_string()],
            },
        };
        drop(state);
        // RM-E1: the receipt already named `document.requirement.reviewed`; the
        // event now travels on the durable outbox (closed payload, §40.6 — ids
        // and the decision only, never the requirement's text).
        self.publish(
            &ctx.scope,
            "document.requirement.reviewed",
            &result.requirement.id,
            1,
            serde_json::json!({
                "requirement_id": result.requirement.id,
                "document_id": document_id,
                "status": format!("{:?}", status).to_lowercase(),
                "evidence_refs": request.evidence_ids.len(),
            }),
        );
        Ok(result)
    }

    // -- DAPI-10 -------------------------------------------------------------

    /// `document.list_requirements`.
    pub fn list_requirements(
        &self,
        ctx: &RequestContext,
        request: &ListRequirements,
    ) -> Result<Page<RequirementCandidate>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let state = self.lock();
        let index = lookup_document(ctx, &state, &request.document_id)?;
        let mut candidates: Vec<RequirementCandidate> = index
            .requirements
            .values()
            .filter(|candidate| {
                request.statuses.is_empty() || request.statuses.contains(&candidate.status)
            })
            .cloned()
            .collect();
        candidates.sort_by(|left, right| left.id.cmp(&right.id));
        build_page(candidates, &request.page)
    }

    // -- DAPI-11 -------------------------------------------------------------
}
