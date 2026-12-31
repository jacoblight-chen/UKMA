//! Delegation tokens (RM-E3).
//!
//! A sub-agent presents the token it was delegated in
//! `RequestContext::delegation_token`. The token names the tenant it belongs
//! to, the scopes that were delegated (a subset of the delegator's) and the
//! instant it expires. The gateway verifies it and ATTENUATES the call's
//! granted scopes to the token's list — a delegation narrows authority, it
//! never widens it, and an expired or over-broad token is refused with a named
//! code instead of riding through unverified.
//!
//! The wire form is `ukma1:<hex(payload)>` where the payload is
//! `v=1;tenant=…;principal=…;scopes=a,b;exp=<unix seconds>` — dependency-free
//! (the crate carries no JSON parser) and unambiguous (no field may contain
//! the `;`/`,` separators).

/// Prefix of a version-1 delegation token.
pub const TOKEN_PREFIX: &str = "ukma1:";

/// Why a delegation token was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DelegationError {
    /// The token is not a well-formed delegation token.
    Malformed {
        /// What is wrong with the token.
        detail: String,
    },
    /// The token expired at the given instant.
    Expired {
        /// When the token expired (Unix seconds).
        expired_at: i64,
        /// The instant it was checked against.
        now: i64,
    },
    /// The token was minted for another tenant.
    TenantMismatch {
        /// The tenant the caller is acting in.
        expected: String,
        /// The tenant the token was minted for.
        actual: String,
    },
    /// The token claims a scope its delegator does not hold.
    ScopeEscalation {
        /// The scope that exceeds the delegator's authority.
        scope: String,
    },
}

impl DelegationError {
    /// The closed-set error code the gateway answers with.
    pub fn code(&self) -> &'static str {
        match self {
            DelegationError::Malformed { .. } => "INVALID_ARGUMENT",
            DelegationError::Expired { .. } => "DELEGATION_EXPIRED",
            DelegationError::TenantMismatch { .. } | DelegationError::ScopeEscalation { .. } => {
                "FORBIDDEN"
            }
        }
    }
}

impl std::fmt::Display for DelegationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DelegationError::Malformed { detail } => {
                write!(formatter, "malformed delegation token: {detail}")
            }
            DelegationError::Expired { expired_at, now } => write!(
                formatter,
                "delegation token expired at {expired_at} (now {now})"
            ),
            DelegationError::TenantMismatch { expected, actual } => write!(
                formatter,
                "delegation token is for tenant `{actual}`, not `{expected}`"
            ),
            DelegationError::ScopeEscalation { scope } => write!(
                formatter,
                "delegation token claims scope `{scope}` the delegator does not hold"
            ),
        }
    }
}

impl std::error::Error for DelegationError {}

/// One delegation grant: tenant, principal, attenuated scopes, expiry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegationToken {
    /// Tenant the delegation was minted for.
    pub tenant_id: String,
    /// Principal the delegation was minted for.
    pub principal_id: String,
    /// Scopes delegated to the sub-agent.
    pub scopes: Vec<String>,
    /// Unix seconds at which the token stops being valid.
    pub expires_at: i64,
}

impl DelegationToken {
    /// Render the token as `ukma1:<hex(payload)>`.
    pub fn encode(&self) -> String {
        let payload = format!(
            "v=1;tenant={};principal={};scopes={};exp={}",
            self.tenant_id,
            self.principal_id,
            self.scopes.join(","),
            self.expires_at
        );
        format!("{TOKEN_PREFIX}{}", crate::entropy::hex(payload.as_bytes()))
    }

    /// Parse a token; a malformed token is a named error, never a default.
    pub fn decode(token: &str) -> Result<Self, DelegationError> {
        let Some(body) = token.strip_prefix(TOKEN_PREFIX) else {
            return Err(DelegationError::Malformed {
                detail: format!("a token starts with `{TOKEN_PREFIX}`"),
            });
        };
        let Some(bytes) = unhex(body) else {
            return Err(DelegationError::Malformed {
                detail: "the payload is not hex".to_string(),
            });
        };
        let Ok(payload) = String::from_utf8(bytes) else {
            return Err(DelegationError::Malformed {
                detail: "the payload is not UTF-8".to_string(),
            });
        };
        let mut version = None;
        let mut tenant = None;
        let mut principal = None;
        let mut scopes = None;
        let mut expires = None;
        for field in payload.split(';') {
            let Some((key, value)) = field.split_once('=') else {
                return Err(DelegationError::Malformed {
                    detail: format!("field `{field}` is not `key=value`"),
                });
            };
            match key {
                "v" => version = Some(value.to_string()),
                "tenant" => tenant = Some(value.to_string()),
                "principal" => principal = Some(value.to_string()),
                "scopes" => {
                    scopes = Some(
                        value
                            .split(',')
                            .filter(|scope| !scope.is_empty())
                            .map(str::to_string)
                            .collect::<Vec<String>>(),
                    )
                }
                "exp" => {
                    expires =
                        Some(
                            value
                                .parse::<i64>()
                                .map_err(|_| DelegationError::Malformed {
                                    detail: format!("exp `{value}` is not a Unix second"),
                                })?,
                        )
                }
                other => {
                    return Err(DelegationError::Malformed {
                        detail: format!("unknown field `{other}`"),
                    })
                }
            }
        }
        if version.as_deref() != Some("1") {
            return Err(DelegationError::Malformed {
                detail: "unknown delegation token version".to_string(),
            });
        }
        let (Some(tenant_id), Some(principal_id), Some(scopes), Some(expires_at)) =
            (tenant, principal, scopes, expires)
        else {
            return Err(DelegationError::Malformed {
                detail: "every field (tenant, principal, scopes, exp) is required".to_string(),
            });
        };
        if tenant_id.trim().is_empty() || scopes.is_empty() {
            return Err(DelegationError::Malformed {
                detail: "a delegation names a tenant and at least one scope".to_string(),
            });
        }
        Ok(Self {
            tenant_id,
            principal_id,
            scopes,
            expires_at,
        })
    }

    /// Verify the token against the caller's authority.
    ///
    /// - expiry: a token at or past `expires_at` is `DELEGATION_EXPIRED`;
    /// - tenant: a token minted for another tenant is refused;
    /// - subset: every delegated scope must be one the delegator holds
    ///   (`*` on the delegator covers everything, the same rule
    ///   [`crate::Principal::holds`] applies) — a delegation narrows.
    pub fn verify(
        &self,
        now: i64,
        tenant_id: &str,
        delegator_scopes: &[String],
    ) -> Result<(), DelegationError> {
        if now >= self.expires_at {
            return Err(DelegationError::Expired {
                expired_at: self.expires_at,
                now,
            });
        }
        if self.tenant_id != tenant_id {
            return Err(DelegationError::TenantMismatch {
                expected: tenant_id.to_string(),
                actual: self.tenant_id.clone(),
            });
        }
        let wildcard = delegator_scopes.iter().any(|held| held == "*");
        if !wildcard {
            for scope in &self.scopes {
                if !delegator_scopes.contains(scope) {
                    return Err(DelegationError::ScopeEscalation {
                        scope: scope.clone(),
                    });
                }
            }
        }
        Ok(())
    }
}

/// Decode a lowercase/uppercase hex string; `None` when it is not hex.
fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        let high = (pair[0] as char).to_digit(16)?;
        let low = (pair[1] as char).to_digit(16)?;
        out.push((high * 16 + low) as u8);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(tenant: &str, scopes: &[&str], expires_at: i64) -> DelegationToken {
        DelegationToken {
            tenant_id: tenant.to_string(),
            principal_id: "user:sub-agent".to_string(),
            scopes: scopes.iter().map(|scope| (*scope).to_string()).collect(),
            expires_at,
        }
    }

    #[test]
    fn a_token_round_trips_through_its_wire_form() {
        let original = token("tenant-a", &["memory:read", "code:read"], 2_000);
        let encoded = original.encode();
        assert!(encoded.starts_with(TOKEN_PREFIX));
        let decoded = DelegationToken::decode(&encoded).expect("decodes");
        assert_eq!(decoded, original);
    }

    #[test]
    fn an_expired_token_is_delegation_expired() {
        let expired = token("tenant-a", &["memory:read"], 1_000);
        let error = expired
            .verify(1_001, "tenant-a", &["memory:read".to_string()])
            .expect_err("expired");
        assert_eq!(error.code(), "DELEGATION_EXPIRED");
        // The boundary itself is expired (the token stops at `expires_at`).
        assert_eq!(
            expired
                .verify(1_000, "tenant-a", &["memory:read".to_string()])
                .unwrap_err()
                .code(),
            "DELEGATION_EXPIRED"
        );
        // One second earlier it is still valid.
        expired
            .verify(999, "tenant-a", &["memory:read".to_string()])
            .expect("still valid");
    }

    #[test]
    fn another_tenants_token_is_refused() {
        let foreign = token("tenant-b", &["memory:read"], 2_000);
        assert_eq!(
            foreign
                .verify(100, "tenant-a", &["memory:read".to_string()])
                .unwrap_err()
                .code(),
            "FORBIDDEN"
        );
    }

    #[test]
    fn a_scope_beyond_the_delegators_authority_is_refused() {
        let broad = token("tenant-a", &["memory:read", "memory:write"], 2_000);
        assert_eq!(
            broad
                .verify(100, "tenant-a", &["memory:read".to_string()])
                .unwrap_err()
                .code(),
            "FORBIDDEN"
        );
        // A wildcard delegator covers every delegated scope.
        broad
            .verify(100, "tenant-a", &["*".to_string()])
            .expect("a wildcard grant covers the delegation");
    }

    #[test]
    fn a_malformed_token_is_a_named_error_never_a_default() {
        for broken in [
            "",
            "not-a-token",
            "ukma1:zz",
            "ukma1:6e6f742d612d7061796c6f6164",
        ] {
            let error = DelegationToken::decode(broken).expect_err("malformed");
            assert_eq!(
                error.code(),
                "INVALID_ARGUMENT",
                "token `{broken}` must be a named refusal"
            );
        }
    }
}
