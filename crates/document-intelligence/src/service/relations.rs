//! Relation extraction (P4-WP5).

use super::*;

impl DocumentService {
    /// `document.extract_relations` — cross references found in the text.
    pub fn extract_relations(
        &self,
        ctx: &RequestContext,
        request: &ExtractRelations,
    ) -> Result<Page<ExtractedRelation>> {
        self.authorizer.require_scope(ctx, SCOPE_ANALYZE)?;
        request.page.validate()?;
        if request.extractor_profile != EXTRACTOR_PROFILE {
            return Err(DocumentError::ModelUnavailable {
                profile: request.extractor_profile.clone(),
            });
        }
        if request.target_tenant_id != ctx.scope.tenant_id
            || request.target_project_id != ctx.scope.project_id
        {
            return Err(DocumentError::CrossScopeDenied {
                requested: format!("{}/{}", request.target_tenant_id, request.target_project_id),
                actual: format!("{}/{}", ctx.scope.tenant_id, ctx.scope.project_id),
            });
        }
        let state = self.lock();
        let index = lookup_document(ctx, &state, &request.document_id)?;
        let mut relations: Vec<ExtractedRelation> = Vec::new();
        for link in &index.links {
            let kind = match link.kind {
                "anchor" => "references",
                "document" => "references",
                "url" => "references_external",
                _ => continue,
            };
            if !request.relation_kinds.is_empty()
                && !request.relation_kinds.iter().any(|wanted| wanted == kind)
            {
                continue;
            }
            let target = if link.kind == "anchor" {
                match index
                    .anchors
                    .iter()
                    .find(|anchor| link.target == format!("#{}", anchor.anchor))
                {
                    Some(anchor) => anchor.block_id.clone(),
                    None => continue,
                }
            } else {
                link.target.clone()
            };
            relations.push(ExtractedRelation {
                source: link.block_id.clone(),
                target,
                relation_kind: kind.to_string(),
                evidence: vec![link.block_id.clone()],
                confidence: if link.kind == "anchor" { 85 } else { 60 },
                verification: ValidationState::Unverified,
            });
        }
        relations.sort_by(|left, right| {
            (&left.source, &left.target).cmp(&(&right.source, &right.target))
        });
        let total = relations.len();
        let document_id = request.document_id.clone();
        let page = build_page(relations, &request.page)?;
        drop(state);
        // RM-E1: `document.extract_relations` declares
        // `document.relation.proposed`. Closed payload, §40.6 — ids and a
        // count only, never the extracted text.
        self.publish(
            &ctx.scope,
            "document.relation.proposed",
            &document_id,
            total as u64,
            serde_json::json!({
                "document_id": document_id,
                "relations": total,
                "extractor_profile": request.extractor_profile,
            }),
        );
        Ok(page)
    }

    // -- DAPI-09 -------------------------------------------------------------
}
