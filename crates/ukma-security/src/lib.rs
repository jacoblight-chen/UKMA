//! Identity, accounts and ACL (ADR-068, M9-S07).
//!
//! The gateway needs to answer three questions before any operation runs: *who
//! is calling*, *which scopes do they hold*, and *may they touch this prefix of
//! the namespace*. This crate answers them with plain data:
//!
//! - a [`Directory`] holds accounts, users, API keys and ACL grants;
//! - [`Directory::resolve`] turns a presented API key into a [`Principal`], or
//!   refuses it;
//! - [`AclGrant`] decides access to a `ukma://` prefix.
//!
//! Invariants (ADR-068):
//! - a key is stored only as a digest, never in clear text;
//! - a revoked key never authenticates again, and revocation is idempotent;
//! - **headers are not credentials**: a role asserted by a request header is
//!   ignored, so `X-UKMA-Role: root` cannot escalate anything;
//! - root exists once, created from `UKMA_ROOT_API_KEY`, and cannot be created
//!   by an ordinary admin call.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

mod entropy;
mod keypolicy;
mod roles;

pub mod delegation;

pub use roles::Role;

/// Environment variable holding the bootstrap root API key.
pub const ENV_ROOT_API_KEY: &str = "UKMA_ROOT_API_KEY";
/// Prefix of every issued key, so a leaked string is recognisable.
pub const KEY_PREFIX: &str = "ukma_sk_";

/// An action an ACL grant can allow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Read records.
    Read,
    /// Write records.
    Write,
    /// Administer the prefix (accounts, keys, deletion).
    Admin,
}

impl Action {
    /// Stable token.
    pub fn as_str(self) -> &'static str {
        match self {
            Action::Read => "read",
            Action::Write => "write",
            Action::Admin => "admin",
        }
    }

    /// Parse a wire token.
    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "read" => Some(Action::Read),
            "write" => Some(Action::Write),
            "admin" => Some(Action::Admin),
            _ => None,
        }
    }
}

/// A resolved caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Principal {
    /// Stable principal id (`user:<id>` or `key:<id>`).
    pub principal_id: String,
    /// Account the principal belongs to.
    pub account_id: String,
    /// Tenant the account owns.
    pub tenant_id: String,
    /// Project the principal defaults to.
    pub project_id: String,
    /// Role.
    pub role: Role,
    /// Scopes the principal holds.
    pub scopes: Vec<String>,
}

impl Principal {
    /// Whether the principal holds every one of `wanted`.
    pub fn holds(&self, wanted: &[&str]) -> bool {
        wanted.iter().all(|scope| {
            self.role == Role::Root
                || self.scopes.iter().any(|held| held == scope)
                || self.scopes.iter().any(|held| held == "*")
        })
    }
}

/// An account: the billing and isolation boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// Account id.
    pub account_id: String,
    /// Tenant the account owns.
    pub tenant_id: String,
    /// Display name.
    pub name: String,
    /// Creation instant (epoch seconds).
    pub created_at: i64,
}

/// A user inside an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    /// User id.
    pub user_id: String,
    /// Owning account.
    pub account_id: String,
    /// Display name.
    pub name: String,
    /// Role inside the account.
    pub role: Role,
    /// Creation instant.
    pub created_at: i64,
}

/// An API key. The clear text is returned once, at issue time; only the digest
/// is stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiKey {
    /// Key id.
    pub key_id: String,
    /// Owning account.
    pub account_id: String,
    /// User the key acts as.
    pub user_id: String,
    /// `sha256:` digest of the clear text.
    pub digest: String,
    /// Scopes the key may use.
    pub scopes: Vec<String>,
    /// Creation instant.
    pub created_at: i64,
    /// Revocation instant, when revoked.
    pub revoked_at: Option<i64>,
}

impl ApiKey {
    /// Whether the key is still usable.
    pub fn is_live(&self) -> bool {
        self.revoked_at.is_none()
    }
}

/// An ACL grant over a `ukma://` prefix.
///
/// A grant with `group: None` is a **direct** grant (the account level, as
/// before); a grant with `group: Some(g)` belongs to that named group, so
/// only its members inherit it (ADR-112: groups = named user sets with
/// advisory ACL inheritance).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AclGrant {
    /// Grant id.
    pub grant_id: String,
    /// Account the grant applies to.
    pub account_id: String,
    /// The owning group, when the grant is a group grant.
    #[serde(default)]
    pub group: Option<String>,
    /// Namespace prefix, e.g. `ukma://acme/repo/memory`.
    pub prefix: String,
    /// Allowed actions.
    pub actions: Vec<Action>,
    /// Creation instant.
    pub created_at: i64,
}

impl AclGrant {
    /// Whether this grant allows `action` on `uri`.
    ///
    /// A prefix matches the node itself and everything under it, never a
    /// sibling: `.../memory` does not cover `.../memoryx`.
    pub fn allows(&self, uri: &str, action: Action) -> bool {
        if !self.actions.contains(&action) {
            return false;
        }
        if uri == self.prefix {
            return true;
        }
        let mut prefix = self.prefix.clone();
        if !prefix.ends_with('/') {
            prefix.push('/');
        }
        uri.starts_with(&prefix)
    }
}

/// A named user set inside an account (ADR-112, S12-S13).
///
/// Membership is advisory: a member inherits the group's grants, but a
/// **direct** decision (an active direct grant, or a direct revocation)
/// dominates the group decision, and a direct revocation dominates the
/// group grants.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    /// Group id.
    pub group_id: String,
    /// Owning account.
    pub account_id: String,
    /// Display name.
    pub name: String,
    /// Member user ids.
    pub members: BTreeSet<String>,
    /// Creation instant (epoch seconds).
    pub created_at: i64,
}

/// The per-memory-type template settings (ADR-112, S12-S14).
///
/// A template is the configuration a deployment seeds as the default for one
/// memory kind (`working` / `episodic` / `semantic` / `procedural`); an
/// account may publish a full replacement override, and deleting the override
/// restores the deployment default. The effective value is the override when
/// one is published, else the default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    /// The default trust score for records of this kind (0-100).
    pub default_trust: u8,
    /// The default TTL in hours for this kind, or `None` for no expiry.
    pub ttl_hours: Option<u32>,
    /// Whether new records of this kind are consolidated by default.
    pub consolidate: bool,
}

impl Template {
    /// Refuse a malformed template (INV-10): the trust score is bounded.
    pub fn validate(&self) -> Result<(), DirectoryError> {
        if self.default_trust > 100 {
            return Err(DirectoryError::Invalid(format!(
                "default_trust is {} but must be 0-100",
                self.default_trust
            )));
        }
        Ok(())
    }
}

/// The four deployment-default templates, keyed by the memory kind token
/// (ADR-112). Seeded once; an account's override replaces one per kind.
pub fn seed_templates() -> BTreeMap<String, Template> {
    let mut templates = BTreeMap::new();
    // Session/agent scoped and budgeted: a short TTL, no consolidation.
    templates.insert(
        "working".to_string(),
        Template {
            default_trust: 50,
            ttl_hours: Some(24),
            consolidate: false,
        },
    );
    // TTL and FSRS driven: a longer TTL, consolidated.
    templates.insert(
        "episodic".to_string(),
        Template {
            default_trust: 50,
            ttl_hours: Some(720),
            consolidate: true,
        },
    );
    // Versioned, evidence-backed facts: higher trust, no expiry, consolidated.
    templates.insert(
        "semantic".to_string(),
        Template {
            default_trust: 70,
            ttl_hours: None,
            consolidate: true,
        },
    );
    // Abstract procedures only: no expiry, not consolidated.
    templates.insert(
        "procedural".to_string(),
        Template {
            default_trust: 60,
            ttl_hours: None,
            consolidate: false,
        },
    );
    templates
}

/// Why an authentication failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthError {
    /// No key was presented.
    MissingKey,
    /// The key is unknown.
    UnknownKey,
    /// The key was revoked.
    RevokedKey,
    /// The user behind the key is gone.
    UnknownUser,
}

impl AuthError {
    /// Registered error code.
    pub fn code(self) -> &'static str {
        match self {
            AuthError::MissingKey | AuthError::UnknownKey | AuthError::RevokedKey => {
                "UNAUTHENTICATED"
            }
            AuthError::UnknownUser => "UNAUTHENTICATED",
        }
    }
}

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AuthError::MissingKey => write!(f, "no API key was presented"),
            AuthError::UnknownKey => write!(f, "unknown API key"),
            AuthError::RevokedKey => write!(f, "the API key was revoked"),
            AuthError::UnknownUser => write!(f, "the key's user does not exist"),
        }
    }
}

impl std::error::Error for AuthError {}

/// Why a directory mutation was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirectoryError {
    /// A field was missing or malformed.
    Invalid(String),
    /// The id already exists.
    Conflict(String),
    /// The id does not exist.
    NotFound(String),
    /// The root account already exists and cannot be created twice.
    RootExists,
    /// The OS random source refused to produce bytes (RM-A1). No credential is
    /// invented to cover for it: a predictable key is worse than no key.
    EntropyUnavailable(String),
    /// The group still has members and cannot be deleted (ADR-112).
    GroupNotEmpty {
        /// Group id.
        group_id: String,
        /// Member count, so the refusal names what it refuses.
        member_count: usize,
    },
}

impl DirectoryError {
    /// Registered error code.
    pub fn code(&self) -> &'static str {
        match self {
            DirectoryError::Invalid(_) => "INVALID_ARGUMENT",
            DirectoryError::Conflict(_) => "LINK_STATE_CONFLICT",
            DirectoryError::NotFound(_) => "NOT_FOUND",
            DirectoryError::RootExists => "POLICY_DENIED",
            DirectoryError::EntropyUnavailable(_) => "INTERNAL",
            DirectoryError::GroupNotEmpty { .. } => "FORBIDDEN",
        }
    }
}

impl std::fmt::Display for DirectoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DirectoryError::Invalid(detail) => write!(f, "{detail}"),
            DirectoryError::Conflict(id) => write!(f, "{id} already exists"),
            DirectoryError::NotFound(id) => write!(f, "{id} not found"),
            DirectoryError::RootExists => write!(f, "the root account already exists"),
            DirectoryError::EntropyUnavailable(detail) => {
                write!(f, "the OS random source is unavailable: {detail}")
            }
            DirectoryError::GroupNotEmpty {
                group_id,
                member_count,
            } => write!(
                f,
                "group {group_id} is not empty ({member_count} member(s)); remove them first"
            ),
        }
    }
}

impl std::error::Error for DirectoryError {}

/// Digest a key. Only this value is ever stored.
pub fn digest_key(clear: &str) -> String {
    let digest = Sha256::digest(clear.as_bytes());
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("sha256:{hex}")
}

/// One audit record of an identity mutation (M9-S07-T5).
///
/// The record carries *who did what to which id* and never a secret: no API
/// key, digest or password ever reaches the log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditRecord {
    /// Mutation token (`account.create`, `key.issue`, `acl.grant`, ...).
    pub action: String,
    /// Principal that performed it.
    pub actor: String,
    /// Id of the affected object.
    pub target: String,
    /// When it happened (Unix seconds).
    pub at: i64,
}

/// The account/user/key/grant store.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Directory {
    accounts: BTreeMap<String, Account>,
    users: BTreeMap<String, User>,
    keys: BTreeMap<String, ApiKey>,
    grants: BTreeMap<String, AclGrant>,
    /// Named user sets (ADR-112, S12-S13).
    #[serde(default)]
    groups: BTreeMap<String, Group>,
    /// Revoked grants, kept as negative decisions (ADR-112): a direct
    /// revocation dominates the group grants while it is recorded; a
    /// fresh direct grant on the same region is a newer decision and
    /// wins.
    #[serde(default)]
    revoked_grants: BTreeMap<String, AclGrant>,
    /// Root account id, once bootstrapped.
    root_account: Option<String>,
    /// Append-only identity audit trail (M9-S07-T5).
    #[serde(default)]
    audit: Vec<AuditRecord>,
    sequence: u64,
    /// The deployment-default templates, keyed by memory kind (ADR-112,
    /// S12-S14). Seeded once; never changed by an account.
    #[serde(default = "seed_templates")]
    deployment_templates: BTreeMap<String, Template>,
    /// Account-published template overrides: account -> kind -> Template
    /// (ADR-112). The effective value is the override, else the default.
    #[serde(default)]
    template_overrides: BTreeMap<String, BTreeMap<String, Template>>,
    /// Frozen user ids (ADR-112, INV-20). Absence is the UNFROZEN state; a
    /// frozen user's write operations are rejected with USER_FROZEN.
    #[serde(default)]
    frozen_users: BTreeSet<String>,
}

impl Default for Directory {
    fn default() -> Self {
        Self {
            accounts: BTreeMap::new(),
            users: BTreeMap::new(),
            keys: BTreeMap::new(),
            grants: BTreeMap::new(),
            groups: BTreeMap::new(),
            revoked_grants: BTreeMap::new(),
            root_account: None,
            audit: Vec::new(),
            sequence: 0,
            deployment_templates: seed_templates(),
            template_overrides: BTreeMap::new(),
            frozen_users: BTreeSet::new(),
        }
    }
}

impl Directory {
    /// An empty directory.
    pub fn new() -> Self {
        Self::default()
    }

    /// Bootstrap the root account from `UKMA_ROOT_API_KEY`.
    ///
    /// A deployment with no root key is valid (nothing can authenticate yet);
    /// the method then returns `None` instead of inventing a key.
    pub fn bootstrap_root(
        &mut self,
        root_key: Option<&str>,
        tenant_id: &str,
        now: i64,
    ) -> Option<ApiKey> {
        let clear = root_key.filter(|key| !key.trim().is_empty())?;
        if self.root_account.is_some() {
            return None;
        }
        self.sequence += 1;
        let account = Account {
            account_id: format!("account-root-{}", self.sequence),
            tenant_id: tenant_id.to_string(),
            name: "root".to_string(),
            created_at: now,
        };
        let user = User {
            user_id: format!("user-root-{}", self.sequence),
            account_id: account.account_id.clone(),
            name: "root".to_string(),
            role: Role::Root,
            created_at: now,
        };
        let key = ApiKey {
            key_id: format!("key-root-{}", self.sequence),
            account_id: account.account_id.clone(),
            user_id: user.user_id.clone(),
            digest: digest_key(clear),
            scopes: vec!["*".to_string()],
            created_at: now,
            revoked_at: None,
        };
        self.root_account = Some(account.account_id.clone());
        self.accounts.insert(account.account_id.clone(), account);
        self.users.insert(user.user_id.clone(), user);
        self.keys.insert(key.key_id.clone(), key.clone());
        self.record_audit("root.bootstrap", "system", "account", now);
        Some(key)
    }

    /// The root account id, once bootstrapped.
    pub fn root_account(&self) -> Option<&str> {
        self.root_account.as_deref()
    }

    /// Append an audit record for an identity mutation (M9-S07-T5).
    ///
    /// The gateway calls this with the acting principal, so the trail names a
    /// human/agent identity rather than just "the directory". `target` is an
    /// id, never a key or a digest.
    pub fn record_audit(&mut self, action: &str, actor: &str, target: &str, now: i64) {
        self.audit.push(AuditRecord {
            action: action.to_string(),
            actor: actor.to_string(),
            target: target.to_string(),
            at: now,
        });
    }

    /// The append-only identity audit trail.
    pub fn audit_log(&self) -> &[AuditRecord] {
        &self.audit
    }

    /// Create an account.
    pub fn create_account(
        &mut self,
        account_id: &str,
        tenant_id: &str,
        name: &str,
        now: i64,
    ) -> Result<Account, DirectoryError> {
        if account_id.trim().is_empty() || tenant_id.trim().is_empty() {
            return Err(DirectoryError::Invalid(
                "account_id and tenant_id are required".to_string(),
            ));
        }
        if self.accounts.contains_key(account_id) {
            return Err(DirectoryError::Conflict(account_id.to_string()));
        }
        let account = Account {
            account_id: account_id.to_string(),
            tenant_id: tenant_id.to_string(),
            name: name.to_string(),
            created_at: now,
        };
        self.accounts
            .insert(account_id.to_string(), account.clone());
        self.record_audit("account.create", "directory", account_id, now);
        Ok(account)
    }

    /// One account by id.
    pub fn account(&self, account_id: &str) -> Option<&Account> {
        self.accounts.get(account_id)
    }

    /// Every account of a tenant.
    pub fn accounts(&self, tenant_id: &str) -> Vec<Account> {
        let mut rows: Vec<Account> = self
            .accounts
            .values()
            .filter(|account| account.tenant_id == tenant_id)
            .cloned()
            .collect();
        rows.sort_by(|left, right| left.account_id.cmp(&right.account_id));
        rows
    }

    /// Create a user inside an account.
    pub fn create_user(
        &mut self,
        account_id: &str,
        user_id: &str,
        name: &str,
        role: Role,
        now: i64,
    ) -> Result<User, DirectoryError> {
        if !self.accounts.contains_key(account_id) {
            return Err(DirectoryError::NotFound(account_id.to_string()));
        }
        if user_id.trim().is_empty() {
            return Err(DirectoryError::Invalid("user_id is required".to_string()));
        }
        if self.users.contains_key(user_id) {
            return Err(DirectoryError::Conflict(user_id.to_string()));
        }
        // A second root inside an ordinary account would be an escalation.
        if role == Role::Root && Some(account_id) != self.root_account.as_deref() {
            return Err(DirectoryError::Invalid(
                "root may only be created by the bootstrap path".to_string(),
            ));
        }
        let user = User {
            user_id: user_id.to_string(),
            account_id: account_id.to_string(),
            name: name.to_string(),
            role,
            created_at: now,
        };
        self.users.insert(user_id.to_string(), user.clone());
        self.record_audit("user.create", "directory", user_id, now);
        Ok(user)
    }

    /// Users of an account.
    pub fn users(&self, account_id: &str) -> Vec<User> {
        let mut rows: Vec<User> = self
            .users
            .values()
            .filter(|user| user.account_id == account_id)
            .cloned()
            .collect();
        rows.sort_by(|left, right| left.user_id.cmp(&right.user_id));
        rows
    }

    /// Issue an API key. Returns the stored key and the clear text, once.
    ///
    /// The clear text is OS entropy (RM-A1), never the sequence or the clock.
    pub fn issue_key(
        &mut self,
        user_id: &str,
        key_id: &str,
        scopes: Vec<String>,
        now: i64,
    ) -> Result<(ApiKey, String), DirectoryError> {
        self.issue_key_from(user_id, key_id, scopes, now, entropy::fill)
    }

    /// [`Self::issue_key`] with an explicit entropy source: the seam that makes
    /// the refusal path provable (a refusing `fill` issues and audits nothing).
    pub(crate) fn issue_key_from(
        &mut self,
        user_id: &str,
        key_id: &str,
        scopes: Vec<String>,
        now: i64,
        fill: impl FnOnce(&mut [u8]) -> Result<(), DirectoryError>,
    ) -> Result<(ApiKey, String), DirectoryError> {
        let user = self
            .users
            .get(user_id)
            .cloned()
            .ok_or_else(|| DirectoryError::NotFound(user_id.to_string()))?;
        if key_id.trim().is_empty() {
            return Err(DirectoryError::Invalid("key_id is required".to_string()));
        }
        if self.keys.contains_key(key_id) {
            return Err(DirectoryError::Conflict(key_id.to_string()));
        }
        // A key never out-ranks its user's role (see `keypolicy`).
        crate::keypolicy::check_key_scopes(user.role, &scopes)?;
        // Entropy is drawn before the first mutation: a refusal leaves no trace.
        let clear = format!(
            "{KEY_PREFIX}{}",
            entropy::credential_from(entropy::API_KEY_ENTROPY_BYTES, fill)?
        );
        let key = ApiKey {
            key_id: key_id.to_string(),
            account_id: user.account_id,
            user_id: user.user_id,
            digest: digest_key(&clear),
            scopes,
            created_at: now,
            revoked_at: None,
        };
        self.keys.insert(key_id.to_string(), key.clone());
        self.record_audit("key.issue", "directory", key_id, now);
        Ok((key, clear))
    }

    /// Revoke a key. Revoking twice is idempotent.
    pub fn revoke_key(&mut self, key_id: &str, now: i64) -> Result<ApiKey, DirectoryError> {
        let (newly_revoked, snapshot) = {
            let key = self
                .keys
                .get_mut(key_id)
                .ok_or_else(|| DirectoryError::NotFound(key_id.to_string()))?;
            if key.revoked_at.is_none() {
                key.revoked_at = Some(now);
                (true, key.clone())
            } else {
                (false, key.clone())
            }
        };
        if newly_revoked {
            self.record_audit("key.revoke", "directory", key_id, now);
        }
        Ok(snapshot)
    }

    /// A key by id.
    pub fn key(&self, key_id: &str) -> Option<&ApiKey> {
        self.keys.get(key_id)
    }

    /// Grant ACL actions over a prefix.
    pub fn grant(
        &mut self,
        account_id: &str,
        grant_id: &str,
        prefix: &str,
        actions: Vec<Action>,
        now: i64,
    ) -> Result<AclGrant, DirectoryError> {
        if !self.accounts.contains_key(account_id) {
            return Err(DirectoryError::NotFound(account_id.to_string()));
        }
        if !prefix.starts_with("ukma://") {
            return Err(DirectoryError::Invalid(
                "an ACL prefix must be a ukma:// URI".to_string(),
            ));
        }
        if actions.is_empty() {
            return Err(DirectoryError::Invalid(
                "a grant must allow at least one action".to_string(),
            ));
        }
        if self.grants.contains_key(grant_id) {
            return Err(DirectoryError::Conflict(grant_id.to_string()));
        }
        let grant = AclGrant {
            grant_id: grant_id.to_string(),
            account_id: account_id.to_string(),
            group: None,
            prefix: prefix.trim_end_matches('/').to_string(),
            actions,
            created_at: now,
        };
        self.grants.insert(grant_id.to_string(), grant.clone());
        self.record_audit("acl.grant", "directory", grant_id, now);
        Ok(grant)
    }

    /// Grant ACL actions over a prefix **to a named group** (ADR-112): only
    /// the group's members inherit it, and a direct decision dominates it.
    pub fn grant_to(
        &mut self,
        group: &Group,
        grant_id: &str,
        prefix: &str,
        actions: Vec<Action>,
        now: i64,
    ) -> Result<AclGrant, DirectoryError> {
        if !self.groups.contains_key(&group.group_id) {
            return Err(DirectoryError::NotFound(group.group_id.to_string()));
        }
        if !prefix.starts_with("ukma://") {
            return Err(DirectoryError::Invalid(
                "an ACL prefix must be a ukma:// URI".to_string(),
            ));
        }
        if actions.is_empty() {
            return Err(DirectoryError::Invalid(
                "a grant must allow at least one action".to_string(),
            ));
        }
        if self.grants.contains_key(grant_id) {
            return Err(DirectoryError::Conflict(grant_id.to_string()));
        }
        let grant = AclGrant {
            grant_id: grant_id.to_string(),
            account_id: group.account_id.clone(),
            group: Some(group.group_id.clone()),
            prefix: prefix.trim_end_matches('/').to_string(),
            actions,
            created_at: now,
        };
        self.grants.insert(grant_id.to_string(), grant.clone());
        self.record_audit("acl.grant", "directory", grant_id, now);
        Ok(grant)
    }

    /// Revoke a grant by id.
    pub fn revoke_grant(&mut self, grant_id: &str) -> Result<AclGrant, DirectoryError> {
        self.revoke_grant_at(grant_id, 0)
    }

    /// Revoke a grant by id, recording the audit instant (M9-S07-T5).
    ///
    /// The revoked grant is kept (ADR-112): for a **direct** grant the
    /// negative decision dominates the group grants while it is recorded;
    /// for a group grant it simply stops matching.
    pub fn revoke_grant_at(
        &mut self,
        grant_id: &str,
        now: i64,
    ) -> Result<AclGrant, DirectoryError> {
        let removed = self
            .grants
            .remove(grant_id)
            .ok_or_else(|| DirectoryError::NotFound(grant_id.to_string()))?;
        self.revoked_grants
            .insert(grant_id.to_string(), removed.clone());
        self.record_audit("acl.revoke", "directory", grant_id, now);
        Ok(removed)
    }

    /// Direct (non-group) grants of an account.
    pub fn grants(&self, account_id: &str) -> Vec<AclGrant> {
        let mut rows: Vec<AclGrant> = self
            .grants
            .values()
            .filter(|grant| grant.account_id == account_id && grant.group.is_none())
            .cloned()
            .collect();
        rows.sort_by(|left, right| left.grant_id.cmp(&right.grant_id));
        rows
    }

    /// Whether `account` may perform `action` on `uri` through a **direct**
    /// grant (the group grants are not consulted here; see [`Directory::can`]).
    pub fn authorise(&self, account_id: &str, uri: &str, action: Action) -> bool {
        self.grants(account_id)
            .iter()
            .any(|grant| grant.allows(uri, action))
    }

    /// Revoked grants, all of them (the negative decisions, ADR-112).
    pub fn revoked_grants(&self) -> Vec<AclGrant> {
        let mut rows: Vec<AclGrant> = self.revoked_grants.values().cloned().collect();
        rows.sort_by(|left, right| left.grant_id.cmp(&right.grant_id));
        rows
    }

    /// A grant by id, active or revoked.
    pub fn find_grant(&self, grant_id: &str) -> Option<&AclGrant> {
        self.grants
            .get(grant_id)
            .or_else(|| self.revoked_grants.get(grant_id))
    }

    /// The account a resolved principal belongs to (M9-S17-T8).
    pub fn principal_account(&self, principal_id: &str) -> Option<&Account> {
        let user_id = principal_id.strip_prefix("user:")?;
        let user = self.users.get(user_id)?;
        self.accounts.get(&user.account_id)
    }

    /// Whether an account has never been granted any ACL prefix.
    ///
    /// A deployment that has not adopted sub-tenant ACLs must keep working, so
    /// "no grants at all" is distinguishable from "grants exist but none cover
    /// this URI". Counts direct and group grants, active and revoked.
    pub fn account_has_no_grants(&self, account_id: &str) -> bool {
        !self
            .grants
            .values()
            .chain(self.revoked_grants.values())
            .any(|grant| grant.account_id == account_id)
    }

    // -- groups (ADR-112, S12-S13) -------------------------------------------

    /// Create a named user set inside an account.
    pub fn create_group(
        &mut self,
        account_id: &str,
        group_id: &str,
        name: &str,
        now: i64,
    ) -> Result<Group, DirectoryError> {
        if !self.accounts.contains_key(account_id) {
            return Err(DirectoryError::NotFound(account_id.to_string()));
        }
        if group_id.trim().is_empty() || name.trim().is_empty() {
            return Err(DirectoryError::Invalid(
                "group_id and name are required".to_string(),
            ));
        }
        if self.groups.contains_key(group_id) {
            return Err(DirectoryError::Conflict(group_id.to_string()));
        }
        let group = Group {
            group_id: group_id.to_string(),
            account_id: account_id.to_string(),
            name: name.to_string(),
            members: BTreeSet::new(),
            created_at: now,
        };
        self.groups.insert(group_id.to_string(), group.clone());
        self.record_audit("group.create", "directory", group_id, now);
        Ok(group)
    }

    /// One group by id.
    pub fn group(&self, group_id: &str) -> Option<&Group> {
        self.groups.get(group_id)
    }

    /// The groups of an account, sorted.
    pub fn groups(&self, account_id: &str) -> Vec<Group> {
        let mut rows: Vec<Group> = self
            .groups
            .values()
            .filter(|group| group.account_id == account_id)
            .cloned()
            .collect();
        rows.sort_by(|left, right| left.group_id.cmp(&right.group_id));
        rows
    }

    /// Delete a group. A non-empty group is refused (ADR-112), naming what it
    /// refuses; deleting an empty group also removes its grants (a grant on a
    /// deleted group is a dangling reference).
    pub fn delete_group(&mut self, group_id: &str, now: i64) -> Result<Group, DirectoryError> {
        let group = self
            .groups
            .get(group_id)
            .cloned()
            .ok_or_else(|| DirectoryError::NotFound(group_id.to_string()))?;
        if !group.members.is_empty() {
            return Err(DirectoryError::GroupNotEmpty {
                group_id: group_id.to_string(),
                member_count: group.members.len(),
            });
        }
        self.groups.remove(group_id);
        for grant_id in self
            .grants
            .values()
            .filter(|grant| grant.group.as_deref() == Some(group_id))
            .map(|grant| grant.grant_id.clone())
            .collect::<Vec<_>>()
        {
            self.grants.remove(&grant_id);
        }
        for grant_id in self
            .revoked_grants
            .values()
            .filter(|grant| grant.group.as_deref() == Some(group_id))
            .map(|grant| grant.grant_id.clone())
            .collect::<Vec<_>>()
        {
            self.revoked_grants.remove(&grant_id);
        }
        self.record_audit("group.delete", "directory", group_id, now);
        Ok(group)
    }

    /// Add a member to a group. Idempotent: re-adding an existing member is a
    /// no-op (the audit records the actual addition).
    pub fn add_member(
        &mut self,
        group_id: &str,
        user_id: &str,
        now: i64,
    ) -> Result<Group, DirectoryError> {
        let user = self
            .users
            .get(user_id)
            .cloned()
            .ok_or_else(|| DirectoryError::NotFound(user_id.to_string()))?;
        let added = {
            let group = self
                .groups
                .get_mut(group_id)
                .ok_or_else(|| DirectoryError::NotFound(group_id.to_string()))?;
            if user.account_id != group.account_id {
                return Err(DirectoryError::Invalid(format!(
                    "user {user_id} belongs to {} and cannot join a group of {}",
                    user.account_id, group.account_id
                )));
            }
            group.members.insert(user_id.to_string())
        };
        if added {
            self.record_audit("group.member.add", "directory", group_id, now);
        }
        Ok(self
            .groups
            .get(group_id)
            .expect("the group was just inspected")
            .clone())
    }

    /// Remove a member from a group. The membership is the refusal.
    pub fn remove_member(
        &mut self,
        group_id: &str,
        user_id: &str,
        now: i64,
    ) -> Result<Group, DirectoryError> {
        let removed = {
            let group = self
                .groups
                .get_mut(group_id)
                .ok_or_else(|| DirectoryError::NotFound(group_id.to_string()))?;
            group.members.remove(user_id)
        };
        if !removed {
            return Err(DirectoryError::NotFound(format!(
                "user {user_id} is not a member of group {group_id}"
            )));
        }
        self.record_audit("group.member.remove", "directory", group_id, now);
        Ok(self
            .groups
            .get(group_id)
            .expect("the group was just inspected")
            .clone())
    }

    /// The groups `user` is a member of, sorted.
    pub fn user_groups(&self, user_id: &str) -> Vec<&Group> {
        let mut rows: Vec<&Group> = self
            .groups
            .values()
            .filter(|group| group.members.contains(user_id))
            .collect();
        rows.sort_by(|left, right| left.group_id.cmp(&right.group_id));
        rows
    }

    /// Whether `user` may perform `action` on `uri` (ADR-112, user level).
    ///
    /// The decision, in order:
    /// 1. an **active direct grant** of the account covers the region:
    ///    allowed (the newest direct decision wins);
    /// 2. otherwise a **direct revocation** of the account covers it:
    ///    refused — it dominates the group grants while it is recorded;
    /// 3. otherwise a grant of **one of the user's groups** covers it:
    ///    allowed (the advisory inheritance);
    /// 4. otherwise refused.
    ///
    /// A revoked *group* grant simply stops matching (it casts no shadow);
    /// a sibling prefix is never covered, as for direct grants.
    pub fn can(&self, user_id: &str, uri: &str, action: Action) -> bool {
        let Some(user) = self.users.get(user_id) else {
            return false;
        };
        let account_id = &user.account_id;
        let direct_allows = self
            .grants
            .values()
            .filter(|grant| grant.account_id == *account_id && grant.group.is_none())
            .any(|grant| grant.allows(uri, action));
        if direct_allows {
            return true;
        }
        let direct_denies = self
            .revoked_grants
            .values()
            .filter(|grant| grant.account_id == *account_id && grant.group.is_none())
            .any(|grant| grant.allows(uri, action));
        if direct_denies {
            return false;
        }
        self.user_groups(user_id).iter().any(|group| {
            self.grants
                .values()
                .filter(|grant| grant.group.as_deref() == Some(&group.group_id))
                .any(|grant| grant.allows(uri, action))
        })
    }

    // -- memory templates (ADR-112, S12-S14) -------------------------------
    /// The sorted memory kind tokens that have a deployment default.
    pub fn template_kinds(&self) -> Vec<String> {
        self.deployment_templates.keys().cloned().collect()
    }

    /// The deployment default for one kind, if it is a known kind.
    pub fn template_default(&self, kind: &str) -> Option<&Template> {
        self.deployment_templates.get(kind)
    }

    /// The account's published override for one kind, if any.
    pub fn template_override(&self, account_id: &str, kind: &str) -> Option<&Template> {
        self.template_overrides.get(account_id)?.get(kind)
    }

    /// The effective template for (account, kind) and its source
    /// (`override` when the account published one, else `default`).
    pub fn effective_template(
        &self,
        account_id: &str,
        kind: &str,
    ) -> Option<(Template, &'static str)> {
        if let Some(override_) = self.template_override(account_id, kind) {
            return Some((override_.clone(), "override"));
        }
        self.template_default(kind)
            .map(|default| (default.clone(), "default"))
    }

    /// Publish the account's override for one kind (a full replacement,
    /// ADR-112). Audited as `template.publish`.
    pub fn publish_template_override(
        &mut self,
        account_id: &str,
        kind: &str,
        template: &Template,
        now: i64,
    ) -> Result<(), DirectoryError> {
        if !self.accounts.contains_key(account_id) {
            return Err(DirectoryError::NotFound(account_id.to_string()));
        }
        if !self.deployment_templates.contains_key(kind) {
            return Err(DirectoryError::NotFound(kind.to_string()));
        }
        template.validate()?;
        self.template_overrides
            .entry(account_id.to_string())
            .or_default()
            .insert(kind.to_string(), template.clone());
        self.record_audit("template.publish", "directory", kind, now);
        Ok(())
    }

    /// Remove the account's override for one kind, restoring the deployment
    /// default (ADR-112). Audited as `template.delete`.
    pub fn delete_template_override(
        &mut self,
        account_id: &str,
        kind: &str,
        now: i64,
    ) -> Result<(), DirectoryError> {
        if !self.accounts.contains_key(account_id) {
            return Err(DirectoryError::NotFound(account_id.to_string()));
        }
        if !self.deployment_templates.contains_key(kind) {
            return Err(DirectoryError::NotFound(kind.to_string()));
        }
        let removed = self
            .template_overrides
            .get_mut(account_id)
            .and_then(|overrides| overrides.remove(kind))
            .is_some();
        if !removed {
            return Err(DirectoryError::NotFound(format!("{kind} has no override")));
        }
        self.record_audit("template.delete", "directory", kind, now);
        Ok(())
    }

    // -- user freeze (ADR-112, INV-20, S12-S14) ---------------------------
    /// A stored user by id.
    pub fn user(&self, user_id: &str) -> Option<&User> {
        self.users.get(user_id)
    }

    /// Whether the user is frozen (the UNFROZEN state is absence).
    pub fn is_user_frozen(&self, user_id: &str) -> bool {
        self.frozen_users.contains(user_id)
    }

    /// Freeze a user (the soft lock, ADR-112 / INV-20). Idempotent: a
    /// second freeze is a no-op and not re-audited. Audited as `user.freeze`.
    /// Returns whether a state transition happened.
    pub fn freeze_user(
        &mut self,
        account_id: &str,
        user_id: &str,
        now: i64,
    ) -> Result<bool, DirectoryError> {
        let user = self
            .users
            .get(user_id)
            .ok_or_else(|| DirectoryError::NotFound(user_id.to_string()))?;
        if user.account_id != account_id {
            return Err(DirectoryError::Invalid(format!(
                "user {user_id} belongs to {} and cannot be frozen in {}",
                user.account_id, account_id
            )));
        }
        let transitioned = self.frozen_users.insert(user_id.to_string());
        if transitioned {
            self.record_audit("user.freeze", "directory", user_id, now);
        }
        Ok(transitioned)
    }

    /// Unfreeze a user, restoring their write access (ADR-112 / INV-20).
    /// Idempotent: unfreezing an unfrozen user is a no-op and not re-audited.
    /// Audited as `user.unfreeze`. Returns whether a transition happened.
    pub fn unfreeze_user(
        &mut self,
        account_id: &str,
        user_id: &str,
        now: i64,
    ) -> Result<bool, DirectoryError> {
        let user = self
            .users
            .get(user_id)
            .ok_or_else(|| DirectoryError::NotFound(user_id.to_string()))?;
        if user.account_id != account_id {
            return Err(DirectoryError::Invalid(format!(
                "user {user_id} belongs to {} and cannot be unfrozen in {}",
                user.account_id, account_id
            )));
        }
        let transitioned = self.frozen_users.remove(user_id);
        if transitioned {
            self.record_audit("user.unfreeze", "directory", user_id, now);
        }
        Ok(transitioned)
    }

    /// Turn a presented key into a principal.
    ///
    /// The comparison happens over digests: the clear text is never stored, so a
    /// leaked directory cannot be replayed.
    pub fn resolve(&self, presented: Option<&str>) -> Result<Principal, AuthError> {
        let clear = presented
            .filter(|key| !key.trim().is_empty())
            .ok_or(AuthError::MissingKey)?;
        let digest = digest_key(clear);
        let key = self
            .keys
            .values()
            .find(|key| key.digest == digest)
            .ok_or(AuthError::UnknownKey)?;
        if !key.is_live() {
            return Err(AuthError::RevokedKey);
        }
        let user = self.users.get(&key.user_id).ok_or(AuthError::UnknownUser)?;
        let account = self
            .accounts
            .get(&key.account_id)
            .ok_or(AuthError::UnknownUser)?;
        Ok(Principal {
            principal_id: format!("user:{}", user.user_id),
            account_id: account.account_id.clone(),
            tenant_id: account.tenant_id.clone(),
            project_id: "default".to_string(),
            role: user.role,
            scopes: key.scopes.clone(),
        })
    }

    /// Number of stored keys (live and revoked).
    pub fn key_count(&self) -> usize {
        self.keys.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory() -> Directory {
        let mut directory = Directory::new();
        assert!(directory
            .bootstrap_root(Some("root-secret"), "acme", 100)
            .is_some());
        directory
    }

    #[test]
    fn the_root_key_resolves_to_a_root_principal() {
        let directory = directory();
        let principal = directory.resolve(Some("root-secret")).expect("resolves");
        assert_eq!(principal.role, Role::Root);
        assert_eq!(principal.tenant_id, "acme");
        assert!(
            principal.holds(&["anything:at:all"]),
            "root holds every scope"
        );
    }

    #[test]
    fn a_key_is_only_stored_as_a_digest() {
        let directory = directory();
        let serialised = serde_json::to_string(&directory).expect("serialises");
        assert!(
            !serialised.contains("root-secret"),
            "the clear key must never be stored"
        );
        assert!(serialised.contains("sha256:"));
    }

    #[test]
    fn a_revoked_key_never_authenticates_again() {
        let mut directory = directory();
        let root = directory.root_account().expect("root").to_string();
        let user = directory
            .create_user(&root, "user-1", "dev", Role::User, 200)
            .expect("user");
        let (key, clear) = directory
            .issue_key(&user.user_id, "key-1", vec!["memory:read".into()], 200)
            .expect("issue");
        assert_eq!(
            directory.resolve(Some(&clear)).expect("live").principal_id,
            format!("user:{}", key.user_id)
        );
        directory.revoke_key("key-1", 300).expect("revoke");
        assert_eq!(
            directory.resolve(Some(&clear)).expect_err("revoked"),
            AuthError::RevokedKey
        );
        // Revoking twice is idempotent and keeps the first instant.
        let again = directory.revoke_key("key-1", 400).expect("revoke again");
        assert_eq!(again.revoked_at, Some(300));
    }

    #[test]
    fn an_unknown_or_missing_key_is_unauthenticated() {
        let directory = directory();
        assert_eq!(
            directory.resolve(None).expect_err("missing"),
            AuthError::MissingKey
        );
        assert_eq!(
            directory
                .resolve(Some("ukma_sk_not_a_key"))
                .expect_err("unknown"),
            AuthError::UnknownKey
        );
    }

    #[test]
    fn a_role_header_cannot_escalate() {
        let mut directory = directory();
        let root = directory.root_account().expect("root").to_string();
        directory
            .create_user(&root, "user-1", "dev", Role::User, 200)
            .expect("user");
        let (_key, clear) = directory
            .issue_key("user-1", "key-1", vec!["memory:read".into()], 200)
            .expect("issue");
        // Resolution only reads the directory: there is no header input at all.
        let principal = directory.resolve(Some(&clear)).expect("resolves");
        assert_eq!(principal.role, Role::User);
        assert!(!principal.holds(&["memory:write"]));
    }

    #[test]
    fn a_second_root_cannot_be_created_by_an_account_admin() {
        let mut directory = directory();
        directory
            .create_account("account-1", "acme", "team", 200)
            .expect("account");
        let error = directory
            .create_user("account-1", "user-root-2", "sneaky", Role::Root, 200)
            .expect_err("escalation");
        assert_eq!(error.code(), "INVALID_ARGUMENT");
    }

    #[test]
    fn accounts_and_users_are_partitioned_by_tenant() {
        let mut directory = directory();
        directory
            .create_account("account-1", "acme", "team", 200)
            .expect("account");
        directory
            .create_account("account-2", "other", "elsewhere", 200)
            .expect("account");
        let acme = directory.accounts("acme");
        assert_eq!(acme.len(), 2, "root + account-1");
        assert!(acme.iter().all(|account| account.tenant_id == "acme"));
        assert_eq!(directory.accounts("other").len(), 1);
        assert_eq!(directory.users("account-1").len(), 0);
    }

    #[test]
    fn an_acl_grant_covers_its_prefix_and_not_a_sibling() {
        let mut directory = directory();
        directory
            .create_account("account-1", "acme", "team", 200)
            .expect("account");
        directory
            .grant(
                "account-1",
                "grant-1",
                "ukma://acme/repo/memory",
                vec![Action::Read, Action::Write],
                200,
            )
            .expect("grant");
        assert!(directory.authorise(
            "account-1",
            "ukma://acme/repo/memory/semantic/1",
            Action::Read
        ));
        assert!(directory.authorise("account-1", "ukma://acme/repo/memory", Action::Write));
        assert!(
            !directory.authorise("account-1", "ukma://acme/repo/memoryx", Action::Read),
            "a sibling prefix is not covered"
        );
        assert!(!directory.authorise("account-1", "ukma://acme/repo/session/1", Action::Read));
        assert!(
            !directory.authorise("account-1", "ukma://acme/repo/memory", Action::Admin),
            "an action the grant does not list"
        );
    }

    #[test]
    fn revoking_a_grant_removes_access() {
        let mut directory = directory();
        directory
            .create_account("account-1", "acme", "team", 200)
            .expect("account");
        directory
            .grant(
                "account-1",
                "grant-1",
                "ukma://acme",
                vec![Action::Read],
                200,
            )
            .expect("grant");
        directory.revoke_grant("grant-1").expect("revoke");
        assert!(!directory.authorise("account-1", "ukma://acme/repo", Action::Read));
        assert_eq!(
            directory.revoke_grant("grant-1").expect_err("gone"),
            DirectoryError::NotFound("grant-1".to_string())
        );
    }

    #[test]
    fn an_empty_deployment_bootstraps_nothing() {
        let mut directory = Directory::new();
        assert!(directory.bootstrap_root(None, "acme", 100).is_none());
        assert_eq!(directory.key_count(), 0);
        assert!(directory.resolve(Some("anything")).is_err());
    }

    #[test]
    fn only_one_root_is_bootstrapped() {
        let mut directory = directory();
        assert!(
            directory
                .bootstrap_root(Some("another"), "acme", 300)
                .is_none(),
            "a second bootstrap does nothing"
        );
        assert_eq!(directory.key_count(), 1);
    }

    #[test]
    fn mc_id_t5_identity_mutations_are_audited_without_secrets() {
        let mut directory = Directory::new();
        directory
            .create_account("account-1", "acme", "Acme", 10)
            .expect("account");
        directory
            .create_user("account-1", "user-1", "Ada", Role::User, 20)
            .expect("user");
        let (_, clear) = directory
            .issue_key("user-1", "key-1", vec!["memory:read".into()], 30)
            .expect("key");
        directory
            .grant(
                "account-1",
                "grant-1",
                "ukma://acme/repo",
                vec![Action::Read],
                40,
            )
            .expect("grant");
        directory.revoke_key("key-1", 50).expect("revoke");
        directory
            .revoke_grant_at("grant-1", 60)
            .expect("revoke grant");

        let actions: Vec<&str> = directory
            .audit_log()
            .iter()
            .map(|record| record.action.as_str())
            .collect();
        assert_eq!(
            actions,
            vec![
                "account.create",
                "user.create",
                "key.issue",
                "acl.grant",
                "key.revoke",
                "acl.revoke"
            ]
        );
        // The audit trail never contains the clear key or its digest.
        let trail = format!("{:?}", directory.audit_log());
        assert!(!trail.contains(&clear));
        assert!(!trail.contains(&digest_key(&clear)));
    }

    // -- groups (ADR-112, S12-S13) ------------------------------------------

    /// A directory with an account, two users and one named group.
    fn group_directory() -> Directory {
        let mut directory = Directory::new();
        directory
            .create_account("account-1", "acme", "Acme", 10)
            .expect("account");
        directory
            .create_user("account-1", "user-1", "Ada", Role::User, 20)
            .expect("user");
        directory
            .create_user("account-1", "user-2", "Grace", Role::User, 30)
            .expect("user");
        directory
            .create_group("account-1", "team-1", "Platform", 40)
            .expect("group");
        directory
    }

    #[test]
    fn a_group_lifecycle_is_audited_and_refused_when_non_empty() {
        let mut directory = group_directory();
        // Add: the member joins; re-adding is a no-op (no second audit).
        directory.add_member("team-1", "user-1", 50).expect("add");
        directory
            .add_member("team-1", "user-1", 60)
            .expect("re-add");
        directory.add_member("team-1", "user-2", 70).expect("add");
        assert_eq!(directory.group("team-1").expect("group").members.len(), 2);
        // Delete: a non-empty group is refused, naming what it refuses.
        let refused = directory.delete_group("team-1", 80).expect_err("non-empty");
        assert_eq!(refused.code(), "FORBIDDEN");
        assert!(
            refused.to_string().contains("team-1"),
            "the refusal names the group: {refused}"
        );
        assert!(
            refused.to_string().contains("2"),
            "it names the members: {refused}"
        );
        // Remove, then the empty group deletes (its grants go with it).
        directory
            .remove_member("team-1", "user-1", 90)
            .expect("remove");
        directory
            .remove_member("team-1", "user-2", 100)
            .expect("remove");
        directory.delete_group("team-1", 110).expect("delete");
        let actions: Vec<&str> = directory
            .audit_log()
            .iter()
            .map(|record| record.action.as_str())
            .collect();
        assert!(actions.contains(&"group.create"));
        assert_eq!(
            actions
                .iter()
                .filter(|token| **token == "group.member.add")
                .count(),
            2,
            "the re-add is not audited: {actions:?}"
        );
        assert!(actions.contains(&"group.member.remove"));
        assert!(actions.contains(&"group.delete"));
    }

    #[test]
    fn the_group_lifecycle_refusals_are_named() {
        let mut directory = group_directory();
        assert_eq!(
            directory
                .create_group("account-1", "team-1", "again", 50)
                .expect_err("conflict")
                .code(),
            "LINK_STATE_CONFLICT"
        );
        assert_eq!(
            directory
                .create_group("ghost", "team-9", "x", 50)
                .expect_err("missing account")
                .code(),
            "NOT_FOUND"
        );
        assert_eq!(
            directory
                .add_member("team-1", "ghost", 50)
                .expect_err("missing user")
                .code(),
            "NOT_FOUND"
        );
        // A user from another account cannot join (cross-account, ADR-112).
        directory
            .create_account("account-2", "acme", "Other", 60)
            .expect("account");
        directory
            .create_user("account-2", "user-3", "Mara", Role::User, 70)
            .expect("user");
        let cross = directory
            .add_member("team-1", "user-3", 80)
            .expect_err("cross");
        assert_eq!(cross.code(), "INVALID_ARGUMENT");
        assert!(
            cross.to_string().contains("user-3"),
            "the refusal names the user: {cross}"
        );
        assert_eq!(
            directory
                .remove_member("team-1", "user-1", 90)
                .expect_err("not a member")
                .code(),
            "NOT_FOUND"
        );
        assert_eq!(
            directory
                .delete_group("ghost", 100)
                .expect_err("missing group")
                .code(),
            "NOT_FOUND"
        );
    }

    #[test]
    fn a_member_inherits_the_group_grant_and_only_the_member() {
        let mut directory = group_directory();
        directory.add_member("team-1", "user-1", 50).expect("add");
        let group = directory.group("team-1").expect("group").clone();
        directory
            .grant_to(
                &group,
                "grant-1",
                "ukma://acme/repo/memory",
                vec![Action::Read],
                60,
            )
            .expect("group grant");
        // The member inherits; the non-member does not; a sibling never is.
        assert!(directory.can("user-1", "ukma://acme/repo/memory", Action::Read));
        assert!(directory.can("user-1", "ukma://acme/repo/memory/deep", Action::Read));
        assert!(!directory.can("user-2", "ukma://acme/repo/memory", Action::Read));
        assert!(!directory.can("user-1", "ukma://acme/repo/memoryx", Action::Read));
        assert!(!directory.can("user-1", "ukma://acme/repo/memory", Action::Write));
        // Removing the member removes the permission.
        directory
            .remove_member("team-1", "user-1", 70)
            .expect("remove");
        assert!(!directory.can("user-1", "ukma://acme/repo/memory", Action::Read));
        // The account-level view never sees the group grant.
        assert!(!directory.authorise("account-1", "ukma://acme/repo/memory", Action::Read));
    }

    #[test]
    fn a_direct_revoke_dominates_the_group_grant_and_a_fresh_grant_wins() {
        let mut directory = group_directory();
        directory.add_member("team-1", "user-1", 50).expect("add");
        let group = directory.group("team-1").expect("group").clone();
        directory
            .grant_to(
                &group,
                "grant-group",
                "ukma://acme/repo/memory",
                vec![Action::Read],
                60,
            )
            .expect("group grant");
        directory
            .grant(
                "account-1",
                "grant-direct",
                "ukma://acme/repo/memory",
                vec![Action::Read],
                70,
            )
            .expect("direct grant");
        assert!(directory.can("user-1", "ukma://acme/repo/memory", Action::Read));
        // The direct revocation dominates the group grant: the member loses
        // the permission even though the group still grants it.
        directory
            .revoke_grant_at("grant-direct", 80)
            .expect("revoke");
        assert!(
            !directory.can("user-1", "ukma://acme/repo/memory", Action::Read),
            "the direct revocation dominates the group grant"
        );
        // A fresh direct grant is a newer decision and wins.
        directory
            .grant(
                "account-1",
                "grant-direct-2",
                "ukma://acme/repo/memory",
                vec![Action::Read],
                90,
            )
            .expect("fresh grant");
        assert!(directory.can("user-1", "ukma://acme/repo/memory", Action::Read));
        // A revoked group grant simply stops matching (no shadow).
        directory
            .revoke_grant_at("grant-group", 100)
            .expect("revoke group grant");
        assert!(
            directory.can("user-1", "ukma://acme/repo/memory", Action::Read),
            "the fresh direct grant still holds"
        );
        directory
            .revoke_grant_at("grant-direct-2", 110)
            .expect("revoke fresh");
        assert!(
            !directory.can("user-1", "ukma://acme/repo/memory", Action::Read),
            "the group grant was revoked and the direct one too"
        );
    }

    #[test]
    fn deleting_an_empty_group_removes_its_grants() {
        let mut directory = group_directory();
        directory.add_member("team-1", "user-1", 50).expect("add");
        let group = directory.group("team-1").expect("group").clone();
        directory
            .grant_to(
                &group,
                "grant-1",
                "ukma://acme/repo/memory",
                vec![Action::Read],
                60,
            )
            .expect("group grant");
        directory
            .remove_member("team-1", "user-1", 70)
            .expect("remove");
        directory.delete_group("team-1", 80).expect("delete");
        assert!(
            directory.find_grant("grant-1").is_none(),
            "the grant is gone"
        );
        assert!(!directory.can("user-1", "ukma://acme/repo/memory", Action::Read));
    }

    #[test]
    fn a_group_grant_requires_an_existing_group() {
        let mut directory = group_directory();
        let ghost = Group {
            group_id: "ghost".to_string(),
            account_id: "account-1".to_string(),
            name: "Ghost".to_string(),
            members: BTreeSet::new(),
            created_at: 50,
        };
        assert_eq!(
            directory
                .grant_to(
                    &ghost,
                    "grant-1",
                    "ukma://acme/repo/memory",
                    vec![Action::Read],
                    60
                )
                .expect_err("missing group")
                .code(),
            "NOT_FOUND"
        );
        // A non-ukma:// prefix and an empty action list are refused.
        let group = directory.group("team-1").expect("group").clone();
        assert_eq!(
            directory
                .grant_to(&group, "grant-2", "https://x", vec![Action::Read], 60)
                .expect_err("prefix")
                .code(),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            directory
                .grant_to(&group, "grant-3", "ukma://acme/repo/memory", vec![], 60)
                .expect_err("actions")
                .code(),
            "INVALID_ARGUMENT"
        );
    }

    #[test]
    fn a_revoked_grant_stays_findable_and_the_adoption_check_counts_groups() {
        let mut directory = group_directory();
        assert!(
            directory.account_has_no_grants("account-1"),
            "fresh: no grants"
        );
        let group = directory.group("team-1").expect("group").clone();
        directory
            .grant_to(
                &group,
                "grant-1",
                "ukma://acme/repo/memory",
                vec![Action::Read],
                60,
            )
            .expect("group grant");
        assert!(!directory.account_has_no_grants("account-1"));
        directory.revoke_grant_at("grant-1", 70).expect("revoke");
        // A revoked grant stays recorded (the negative decision) and the
        // adoption check counts it; an account with nothing at all has none.
        assert!(directory.find_grant("grant-1").is_some());
        assert!(!directory.account_has_no_grants("account-1"));
        directory
            .create_account("account-2", "acme", "Bare", 80)
            .expect("account");
        assert!(directory.account_has_no_grants("account-2"));
    }

    fn template_directory() -> Directory {
        let mut directory = Directory::new();
        directory
            .create_account("account-1", "acme", "Acme", 10)
            .expect("account");
        directory
            .create_user("account-1", "user-1", "Ada", Role::User, 20)
            .expect("user");
        directory
    }

    #[test]
    fn the_template_seeds_four_defaults_and_the_tri_state_resolves() {
        let mut directory = template_directory();
        // Seeded: four kinds, sorted.
        assert_eq!(
            directory.template_kinds(),
            vec!["episodic", "procedural", "semantic", "working"]
        );
        // A fresh account's effective value is the deployment default.
        let (effective, source) = directory
            .effective_template("account-1", "semantic")
            .expect("semantic");
        assert_eq!(source, "default");
        assert_eq!(effective.default_trust, 70);
        // Publish an override: the effective value flips to the override.
        let override_ = Template {
            default_trust: 90,
            ttl_hours: Some(1),
            consolidate: false,
        };
        directory
            .publish_template_override("account-1", "semantic", &override_, 30)
            .expect("publish");
        let (effective, source) = directory
            .effective_template("account-1", "semantic")
            .expect("semantic");
        assert_eq!(source, "override");
        assert_eq!(effective.default_trust, 90);
        // Delete: the effective value falls back to the default.
        directory
            .delete_template_override("account-1", "semantic", 40)
            .expect("delete");
        let (effective, source) = directory
            .effective_template("account-1", "semantic")
            .expect("semantic");
        assert_eq!(source, "default");
        assert_eq!(effective.default_trust, 70);
        // The audit trail records exactly one publish and one delete.
        let actions: Vec<&str> = directory
            .audit_log()
            .iter()
            .map(|record| record.action.as_str())
            .collect();
        assert_eq!(
            actions
                .iter()
                .filter(|token| **token == "template.publish")
                .count(),
            1
        );
        assert_eq!(
            actions
                .iter()
                .filter(|token| **token == "template.delete")
                .count(),
            1
        );
    }

    #[test]
    fn the_template_refusals_are_named() {
        let mut directory = template_directory();
        // An unknown kind is a named refusal (it has no deployment default).
        assert!(directory.template_default("bogus").is_none());
        let template = Template {
            default_trust: 10,
            ttl_hours: None,
            consolidate: false,
        };
        assert_eq!(
            directory
                .publish_template_override("account-1", "bogus", &template, 30)
                .expect_err("kind")
                .code(),
            "NOT_FOUND"
        );
        // An unknown account has no override: its effective value is the
        // deployment default (account existence is checked by the handler and
        // by publish/delete, not by resolution).
        let (effective, source) = directory
            .effective_template("ghost", "semantic")
            .expect("semantic");
        assert_eq!(source, "default");
        assert_eq!(effective.default_trust, 70);
        assert_eq!(
            directory
                .publish_template_override("ghost", "semantic", &template, 30)
                .expect_err("account")
                .code(),
            "NOT_FOUND"
        );
        // A malformed template (trust above 100) is a named refusal.
        let malformed = Template {
            default_trust: 101,
            ttl_hours: None,
            consolidate: false,
        };
        assert_eq!(
            directory
                .publish_template_override("account-1", "semantic", &malformed, 30)
                .expect_err("trust")
                .code(),
            "INVALID_ARGUMENT"
        );
        // Deleting a kind with no override is a named refusal.
        assert_eq!(
            directory
                .delete_template_override("account-1", "semantic", 40)
                .expect_err("no override")
                .code(),
            "NOT_FOUND"
        );
    }

    #[test]
    fn the_user_freeze_state_machine_is_audited_and_idempotent() {
        let mut directory = template_directory();
        assert!(!directory.is_user_frozen("user-1"), "fresh: unfrozen");
        // Freeze: the transition happens and is audited once.
        assert!(directory
            .freeze_user("account-1", "user-1", 30)
            .expect("freeze"));
        assert!(directory.is_user_frozen("user-1"));
        // Re-freeze: idempotent (no transition, no second audit).
        assert!(!directory
            .freeze_user("account-1", "user-1", 40)
            .expect("re-freeze"));
        // Unfreeze: the transition happens and is audited.
        assert!(directory
            .unfreeze_user("account-1", "user-1", 50)
            .expect("unfreeze"));
        assert!(!directory.is_user_frozen("user-1"));
        // Re-unfreeze: idempotent.
        assert!(!directory
            .unfreeze_user("account-1", "user-1", 60)
            .expect("re-unfreeze"));
        let actions: Vec<&str> = directory
            .audit_log()
            .iter()
            .map(|record| record.action.as_str())
            .collect();
        assert_eq!(
            actions
                .iter()
                .filter(|token| **token == "user.freeze")
                .count(),
            1
        );
        assert_eq!(
            actions
                .iter()
                .filter(|token| **token == "user.unfreeze")
                .count(),
            1
        );
    }

    #[test]
    fn the_user_freeze_refusals_are_named() {
        let mut directory = template_directory();
        // An unknown user is a named refusal.
        assert_eq!(
            directory
                .freeze_user("account-1", "ghost", 30)
                .expect_err("user")
                .code(),
            "NOT_FOUND"
        );
        // A user in a different account is a named refusal (names both).
        directory
            .create_account("account-2", "acme", "Other", 40)
            .expect("account");
        directory
            .create_user("account-2", "user-2", "Eve", Role::User, 50)
            .expect("user");
        let refused = directory
            .freeze_user("account-2", "user-1", 60)
            .expect_err("cross-account");
        assert_eq!(refused.code(), "INVALID_ARGUMENT");
        assert!(refused.to_string().contains("user-1"));
        assert!(refused.to_string().contains("account-2"));
    }
}
