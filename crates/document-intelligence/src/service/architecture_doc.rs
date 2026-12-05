//! Architecture document generation from code facts.

use super::*;

impl DocumentService {
    /// `document.generate_architecture_doc`: renders the markdown document
    /// from the code facts supplied through the facts port.
    pub fn generate_architecture_doc(
        &self,
        ctx: &RequestContext,
        request: &GenerateArchitectureDoc,
    ) -> Result<ArchitectureDoc> {
        self.authorizer.require_scope(ctx, SCOPE_ANALYZE)?;
        if request.repository_id.trim().is_empty() {
            return Err(DocumentError::InvalidArgument {
                field: "repository_id",
                reason: "must be non-empty".into(),
            });
        }
        let port = self
            .architecture
            .as_ref()
            .ok_or_else(|| DocumentError::ModelUnavailable {
                profile: "architecture-facts".to_string(),
            })?;
        let facts = port.facts(&request.repository_id, &request.revision)?;
        if facts.sections.len() != facts.section_titles.len() {
            return Err(DocumentError::InvalidArgument {
                field: "facts",
                reason: "section titles must pair 1:1 with sections".into(),
            });
        }
        let title = request
            .title
            .clone()
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| format!("Architecture: {}", request.repository_id));
        let mut markdown = String::new();
        markdown.push_str(&format!("# {title}\n\n"));
        markdown.push_str(&format!(
            "_Generated from `{}/{}._\n\n",
            request.repository_id, request.revision
        ));
        for (title, section) in facts.section_titles.iter().zip(&facts.sections) {
            markdown.push_str(&format!("## {title}\n\n{section}\n\n"));
        }
        Ok(ArchitectureDoc {
            markdown,
            source: "code_graph".to_string(),
            sections: facts.section_titles,
        })
    }
}
