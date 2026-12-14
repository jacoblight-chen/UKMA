//! P3 (W-3.2) — bespoke MyBatis mapper XML extractor.
//!
//! A MyBatis mapper file is an XML document whose named SQL statements are
//! the callable surface. It is not a program, so this clean-room,
//! regex/token-based extractor (D6 C-a: no upstream code copied) models the
//! *statement* surface:
//!   - `<mapper namespace="...">` -> the file module is qualified by the
//!     namespace (`com.example.UserMapper`);
//!   - `<select|insert|update|delete id="S">` -> Function symbols (a named
//!     SQL operation, invokable from the interface);
//!   - `<sql|resultMap|parameterMap id="S">` -> Other symbols (reusable
//!     fragments / mappings);
//!   - `<include refid="X"/>` is NOT modelled here: it is resolved against
//!     the global symbol map by the synthesis layer
//!     (`SfcTemplateSynthesizer`), which can link across mapper files.
//!
//! Honest boundary (recorded per slice): the statement symbols are resolved
//! text declarations. The include references are synthesis edges (never
//! `static_exact`).

use crate::{CodeError, CodeLocation, CodeResult, ParsedSource, Resolution, Symbol, SymbolKind};

use regex::Regex;

/// Extract the MyBatis mapper statement surface from `source`.
#[allow(clippy::useless_conversion)]
pub fn extract(path: &str, source: &str) -> CodeResult<ParsedSource> {
    if path.is_empty() {
        return Err(CodeError::InvalidArgument {
            field: "path".into(),
            reason: "must be non-empty".into(),
        });
    }
    let stem = file_stem(path);
    let lines: Vec<&str> = source.lines().collect();

    // The mapper namespace, when present (the module is qualified by it).
    let ns_re = Regex::new(r#"<mapper\b[^>]*namespace\s*=\s*["']([^"']+)["']"#)
        .expect("mybatis namespace regex");
    let namespace = lines
        .iter()
        .find_map(|line| {
            ns_re
                .captures(line)
                .map(|m| m.get(1).unwrap().as_str().to_string())
        })
        .unwrap_or(stem.clone());

    // The file module (line 1..last), qualified by the namespace.
    let module_id = format!("sym:{namespace}:sample");
    let mut symbols = vec![Symbol {
        id: module_id,
        name: namespace.clone(),
        qualified_name: namespace.clone(),
        kind: SymbolKind::Module,
        definition: CodeLocation {
            file_id: format!("file:{path}"),
            revision: "worktree".into(),
            line_start: 1,
            line_end: lines.len() as u32,
            qualified_name: None,
        },
        language: "mybatis".into(),
        resolution: Resolution::Resolved,
        signature: None,
        visibility: None,
        evidence_ids: vec![format!("ev:{path}:1")],
    }];

    // A statement / fragment opening tag: `<tag ... id="X">`.
    let stmt_re = Regex::new(r#"<([a-zA-Z]+)\b[^>]*\bid\s*=\s*["']([^"']+)["']"#)
        .expect("mybatis statement regex");

    for (idx, line) in lines.iter().enumerate() {
        let line_no = (idx + 1) as u32;
        for m in stmt_re.captures_iter(line) {
            let tag = m.get(1).unwrap().as_str();
            let name = m.get(2).unwrap().as_str();
            if !is_identifier(name) {
                continue;
            }
            // A statement is a named SQL operation; a sql / resultMap /
            // parameterMap entry is a reusable fragment / mapping.
            let kind = match tag {
                "select" | "insert" | "update" | "delete" => SymbolKind::Function,
                "sql" | "resultMap" | "parameterMap" => SymbolKind::Other,
                _ => continue,
            };
            let qname = format!("{namespace}.{name}");
            let id = format!("sym:{namespace}:{qname}");
            if !symbols.iter().any(|s| s.id == id) {
                symbols.push(Symbol {
                    id: id.clone(),
                    name: name.to_string(),
                    qualified_name: qname,
                    kind,
                    definition: CodeLocation {
                        file_id: format!("file:{path}"),
                        revision: "worktree".into(),
                        line_start: line_no,
                        line_end: line_no,
                        qualified_name: None,
                    },
                    language: "mybatis".into(),
                    resolution: Resolution::Resolved,
                    signature: None,
                    visibility: None,
                    evidence_ids: vec![format!("ev:{path}:{line_no}:{name}")],
                });
            }
        }
    }

    Ok(ParsedSource {
        language: "mybatis".into(),
        content_hash: content_hash(source),
        parser_version: "mybatis-bespoke-1.0/ts-0.25.10".into(),
        symbols,
        edges: Vec::new(),
        diagnostics: Vec::new(),
    })
}

/// A single identifier segment (letters/digits/underscore, not starting
/// with a digit).
fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn file_stem(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let name = name.split('.').next().unwrap_or(name);
    name.to_string()
}

fn content_hash(source: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(source.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mybatis_extracts_statements_and_fragments() {
        let src = r#"<?xml version="1.0" encoding="UTF-8"?>
<mapper namespace="com.example.UserMapper">
    <sql id="userColumns">id, name, email</sql>
    <resultMap id="userResult" type="User">
        <id property="id" column="id"/>
    </resultMap>
    <select id="findUser" resultType="User">
        SELECT * FROM user WHERE id = #{id}
    </select>
    <insert id="insertUser" parameterType="User">
        INSERT INTO user (name) VALUES (#{name})
    </insert>
    <update id="updateEmail">
        UPDATE user SET email = #{email} WHERE id = #{id}
    </update>
    <delete id="deleteUser">
        DELETE FROM user WHERE id = #{id}
    </delete>
</mapper>
"#;
        let parsed = extract("mappers/UserMapper.xml", src).expect("parse ok");
        // The module is qualified by the namespace.
        assert!(
            parsed
                .symbols
                .iter()
                .any(|s| s.kind == SymbolKind::Module && s.name == "com.example.UserMapper"),
            "the module is qualified by the mapper namespace"
        );
        // The four statement kinds are Function symbols.
        for name in ["findUser", "insertUser", "updateEmail", "deleteUser"] {
            assert!(
                parsed
                    .symbols
                    .iter()
                    .any(|s| s.name == name && s.kind == SymbolKind::Function),
                "{name} is a statement (Function)"
            );
        }
        // The fragments / mappings are Other symbols.
        assert!(
            parsed
                .symbols
                .iter()
                .any(|s| s.name == "userColumns" && s.kind == SymbolKind::Other),
            "<sql> is a reusable fragment"
        );
        assert!(
            parsed
                .symbols
                .iter()
                .any(|s| s.name == "userResult" && s.kind == SymbolKind::Other),
            "<resultMap> is a mapping"
        );
        // Statements are qualified under the namespace.
        assert!(parsed
            .symbols
            .iter()
            .any(|s| s.qualified_name == "com.example.UserMapper.findUser"));
        // The extractor itself emits no edges (the synthesis layer links the
        // <include refid="..."/> — which can span mapper files).
        assert!(parsed.edges.is_empty());
    }

    #[test]
    fn mybatis_without_namespace_uses_file_stem() {
        let src = r#"<mapper>
    <select id="findAll">SELECT * FROM t</select>
</mapper>
"#;
        let parsed = extract("mappers/Plain.xml", src).expect("ok");
        assert!(
            parsed
                .symbols
                .iter()
                .any(|s| s.kind == SymbolKind::Module && s.name == "Plain"),
            "without a namespace the module is the file stem"
        );
        assert!(parsed
            .symbols
            .iter()
            .any(|s| s.qualified_name == "Plain.findAll"));
    }

    #[test]
    fn mybatis_symbols_validate() {
        let src = r#"<mapper namespace="a.b.C">
    <select id="x">SELECT 1</select>
</mapper>
"#;
        let parsed = extract("mappers/v.xml", src).expect("ok");
        for s in &parsed.symbols {
            s.definition.validate().expect("span valid");
        }
    }

    #[test]
    fn mybatis_rejects_empty_path() {
        assert!(extract("", "<mapper/>").is_err());
    }
}
