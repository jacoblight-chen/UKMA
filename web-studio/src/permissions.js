// Permission filtering for the studio (MC-UI-05).
//
// The gateway is the authority: it refuses an operation whose scope is missing.
// The studio does the same reduction client-side for a different reason — so an
// operator never sees an action that would fail. Hiding a button is not access
// control; it is honesty about what this principal can do.

/** Scopes the studio reasons about. */
export const SCOPES = {
  read: 'memory:read',
  write: 'memory:write',
  review: 'memory:review',
  forget: 'memory:forget',
  manage: 'memory:manage',
  systemManage: 'system:manage',
  systemRead: 'system:read',
  keyAdmin: 'system:key_admin',
  documentRead: 'document:read',
  documentIndex: 'document:index',
  documentIndexAdmin: 'document:index_admin',
  documentReview: 'document:review',
  analyze: 'document:analyze',
  sessionManage: 'memory:session_manage',
  snapshot: 'system:snapshot',
  kanbanRead: 'kanban:read',
  kanbanWrite: 'kanban:write',
  namespaceRead: 'namespace:read',
  namespaceWrite: 'namespace:write',
  gatewayRead: 'gateway:read',
  gatewayWrite: 'gateway:write',
  gatewayAdmin: 'gateway:admin',
  procedureWrite: 'memory:procedure_write',
  procedureReview: 'memory:procedure_review',
  consolidate: 'memory:consolidate',
  // Fractal memory domain (memory-domain): agent-scope grants and folding.
  delegate: 'memory:delegate',
  fold: 'memory:fold',
  skillRead: 'skill:read',
  skillWrite: 'skill:write',
  // Code intelligence (code-intelligence/src/service/mod.rs)
  codeRead: 'code:read',
  codeIndex: 'code:index',
  codeIndexAdmin: 'code:index_admin',
  // Traceability (traceability-engine/src/service.rs)
  traceRead: 'trace:read',
  traceWrite: 'trace:write',
  traceVerify: 'trace:verify',
  traceApprove: 'trace:approve',
  traceAdmin: 'trace:admin',
  // Database intelligence (database-intelligence; registry DBAPI-01..06)
  databaseRead: 'database:read',
  databaseConnect: 'database:connect',
  databaseQuery: 'database:query',
};

/**
 * The scope set a standalone (hand-opened, no injection, no `?scopes=`) local
 * studio acts with: the union of every scope the studio reasons about.
 *
 * Why this is honest (I-4): the local/development gateway
 * (`ukma_mcp::default_gateway`) uses the default `ScopeResolver`,
 * `EnvelopeScopes` — documented as a development profile that trusts the
 * envelope's scopes. With no API key the server does not override the
 * envelope (`apply_principal` runs only for a resolved key), so the scopes the
 * studio declares are exactly what the gateway grants: offering the full
 * console is offering exactly what works. A real deployment opens the studio
 * via `/studio/config.json` with a resolved identity (API key / static
 * grants); the server then overrides the envelope with the granted scopes, so
 * this default is never the authority there.
 */
export const DEFAULT_DEV_SCOPES = [...new Set(Object.values(SCOPES))];

/**
 * @typedef {object} Capabilities
 * @property {boolean} canBrowse
 * @property {boolean} canEdit
 * @property {boolean} canReview
 * @property {boolean} canDelete
 * @property {boolean} canExport
 * @property {boolean} canSeeGraph
 * @property {boolean} canBrowseDocuments
 * @property {boolean} canReadSystem
 * @property {boolean} canKeyAdmin
 * @property {boolean} canManageWatches
 * @property {boolean} canSeeLogs
 * @property {boolean} canGatewayWrite
 * @property {boolean} canManageMemoryAssets
 * @property {boolean} canManageSessions
 * @property {boolean} canDeleteSessions
 * @property {boolean} canIngestDocuments
 * @property {boolean} canRemoveSources
 * @property {boolean} canListRequirements
 * @property {boolean} canExtractRequirements
 * @property {boolean} canReviewRequirements
 * @property {boolean} canManageSkills
 * @property {boolean} canReadSkills
 * @property {boolean} canRegisterSkill
 * @property {boolean} canManageWorking
 * @property {boolean} canManagePrivacy
 * @property {boolean} canReadPrivacy
 * @property {boolean} canWritePrivacy
 * @property {boolean} canSearchRules
 * @property {boolean} canManageRules
 * @property {boolean} canManageProcedures
 * @property {boolean} canReviewProcedures
 * @property {boolean} canTriggerConsolidation
 * @property {boolean} canReconsolidate
 * @property {boolean} canManageConsolidation  * @property {boolean} canDelegateMemory
  * @property {boolean} canFoldMemory * @property {boolean} canEvaluateEviction
 * @property {boolean} canManageNamespaceWrites
 * @property {boolean} canManageJobs
 * @property {boolean} canManageTemplates
 * @property {boolean} canManageSnapshots
 * @property {boolean} canManageKanban
 * @property {boolean} canManageGateway
 * @property {boolean} canPurgeGateway
 * @property {boolean} canAnalyzeDocuments
 * @property {boolean} canReadCode
 * @property {boolean} canIndexCode
 * @property {boolean} canAdminCodeIndex
 * @property {boolean} canReadTrace
 * @property {boolean} canWriteTrace
 * @property {boolean} canVerifyTrace
 * @property {boolean} canApproveTrace
 * @property {boolean} canAdminTrace
 * @property {boolean} canReadDatabase
 * @property {boolean} canConnectDatabase
 * @property {boolean} canQueryDatabase
 * @property {boolean} canManageConfig
 */

/**
 * Reduce a scope list to what the studio should offer.
 *
 * @param {string[]} scopes
 * @returns {Capabilities}
 */
export function capabilities(scopes) {
  const has = (scope) => Array.isArray(scopes) && scopes.includes(scope);
  return {
    canBrowse: has(SCOPES.read),
    canEdit: has(SCOPES.write) && has(SCOPES.read),
    canReview: has(SCOPES.review) && has(SCOPES.read),
    canDelete: has(SCOPES.forget) && has(SCOPES.read),
    canExport: has(SCOPES.systemManage),
    canSeeGraph: has(SCOPES.read),
    canBrowseDocuments: has(SCOPES.documentRead),
    canReadSystem: has(SCOPES.systemRead),
    canKeyAdmin: has(SCOPES.keyAdmin),
    canManageWatches: has(SCOPES.documentIndex),
    canSeeLogs: has(SCOPES.gatewayRead),
    canGatewayWrite: has(SCOPES.gatewayWrite),
    // Knowledge-asset consoles (the admin surface). Each gate is an explicit
    // conjunction of registry `required_scopes` — never derived, so the UI
    // cannot drift from the gateway's scope check.
    canManageMemoryAssets: has(SCOPES.write) && has(SCOPES.read),
    canManageSessions: has(SCOPES.write) && has(SCOPES.read),
    // Session deletion is a separate scope from writing; a principal with
    // write but without session_manage sees append/commit but no delete.
    canDeleteSessions: has(SCOPES.sessionManage) && has(SCOPES.read),
    canIngestDocuments: has(SCOPES.documentIndex),
    canRemoveSources: has(SCOPES.documentIndexAdmin),
    // Requirements (design §5.11), cross-checked with the Rust
    // `required_scopes` (V-4): `document.list_requirements` needs
    // `document:read`; `document.extract_requirements` needs
    // `document:analyze`; `document.review_requirement` needs
    // `document:review`. Each gate is a single scope (the document scope
    // family, not the memory scope family).
    canListRequirements: has(SCOPES.documentRead),
    canExtractRequirements: has(SCOPES.analyze),
    canReviewRequirements: has(SCOPES.documentReview),
    canManageSkills: has(SCOPES.skillWrite),
    canReadSkills: has(SCOPES.skillRead),
    // Registering a skill enters the procedure pipeline; it is not the
    // `skill.create` direct store (the two surfaces are shown side by side).
    canRegisterSkill: has(SCOPES.procedureWrite),
    canManageWorking: has(SCOPES.write) && has(SCOPES.read),
    canManagePrivacy: has(SCOPES.write) && has(SCOPES.read),
    // Per-operation privacy gates, cross-checked with the Rust
    // `required_scopes` (V-4): get/scan need `memory:read`; upsert/activate
    // need `memory:write` alone (the service does not require read for the
    // write operations, so a write-only principal may catalogue and toggle).
    // There is no bulk list and no delete in the registry — honesty (I-4).
    canReadPrivacy: has(SCOPES.read),
    canWritePrivacy: has(SCOPES.write),
    // Rules & recall policy (design §5.7), cross-checked with the Rust
    // `required_scopes` (V-4): `rule_search` needs `memory:read`; `rule_compile`
    // and `recall_policy_set` need `memory:manage` *alone* (a manage-only
    // principal may compile a rule or set the recall policy without read —
    // the mirror of the working eviction finding). The registry has no bulk
    // list and no delete — honesty (I-4).
    canSearchRules: has(SCOPES.read),
    canManageRules: has(SCOPES.manage),
    // Procedures (design §5.8), cross-checked with the Rust `required_scopes`
    // (V-4): `register_procedure_candidate` and `record_procedure_outcome`
    // need `memory:procedure_write` *alone* (a write-only principal may
    // register and record runs without the review scope); `review_procedure`
    // needs `memory:procedure_review` *alone*. The registry has no list and
    // no delete — honesty (I-4).
    canManageProcedures: has(SCOPES.procedureWrite),
    canReviewProcedures: has(SCOPES.procedureReview),
    // Consolidation (design §5.9), cross-checked with the Rust
    // `required_scopes` (V-4): `consolidate` needs `memory:consolidate` alone;
    // `begin_reconsolidation` and `commit_reconsolidation` need `memory:write`
    // *alone* (a write-only principal may open a window and commit a patch
    // without the consolidate scope); `get_consolidation_job` and `get_budget`
    // need `memory:read` alone. The registry has no bulk job list and no
    // delete — consolidation is an asynchronous background Job the console
    // triggers and checks by id (I-4 honesty).
    canTriggerConsolidation: has(SCOPES.consolidate),
    canReconsolidate: has(SCOPES.write),
    canReadConsolidation: has(SCOPES.read),
    // The section is offered when either sub-capability exists; each button
    // is gated by its own scope above.
    canManageConsolidation:
      has(SCOPES.consolidate) || has(SCOPES.write),
    // Fractal memory domain, cross-checked with the Rust `required_scopes`
    // (memory-domain): `open_agent_scope` / `close_agent_scope` need
    // `memory:delegate` alone; `memory.fold` needs `memory:fold` alone.
    canDelegateMemory: has(SCOPES.delegate),
    canFoldMemory: has(SCOPES.fold),
    // `memory.evaluate_eviction` is a manage-level probe (registry).
    canEvaluateEviction: has(SCOPES.manage),
    canManageNamespaceWrites: has(SCOPES.namespaceWrite) && has(SCOPES.namespaceRead),
    canManageJobs: has(SCOPES.systemManage) && has(SCOPES.systemRead),
    canManageTemplates: has(SCOPES.keyAdmin),
    canManageSnapshots: has(SCOPES.snapshot),
    canManageKanban: has(SCOPES.kanbanWrite) && has(SCOPES.kanbanRead),
    canManageGateway: has(SCOPES.gatewayWrite) && has(SCOPES.gatewayRead),
    canPurgeGateway: has(SCOPES.gatewayAdmin),
    canAnalyzeDocuments: has(SCOPES.analyze),
    // Code intelligence (code-intelligence/src/service/mod.rs)
    canReadCode: has(SCOPES.codeRead),
    canIndexCode: has(SCOPES.codeIndex),
    canAdminCodeIndex: has(SCOPES.codeIndexAdmin),
    // Traceability (traceability-engine/src/service.rs)
    canReadTrace: has(SCOPES.traceRead),
    canWriteTrace: has(SCOPES.traceWrite),
    canVerifyTrace: has(SCOPES.traceVerify),
    canApproveTrace: has(SCOPES.traceApprove),
    canAdminTrace: has(SCOPES.traceAdmin),
    // Database intelligence (registry DBAPI-01..06), cross-checked with the
    // Rust `required_scopes`: connect/disconnect need `database:connect`;
    // connections/profile need `database:read`; query/generate need
    // `database:query`. Each gate is a single scope, never derived.
    canReadDatabase: has(SCOPES.databaseRead),
    canConnectDatabase: has(SCOPES.databaseConnect),
    canQueryDatabase: has(SCOPES.databaseQuery),
    // Gateway runtime configuration (`system.update_configuration`, SYS-47).
    // Distinct from `canExport` (same scope, different console) so the
    // settings page states what it gates.
    canManageConfig: has(SCOPES.systemManage),
  };
}

/**
 * Filter a search page to the records this principal may see.
 *
 * The response is already scope-filtered by the gateway, so this is a
 * belt-and-braces check: a record without a `reference.id` cannot be rendered
 * or acted on, so it is dropped rather than shown as a broken row.
 *
 * @param {string[]} scopes
 * @param {{items?: unknown[]}} page
 * @returns {unknown[]}
 */
export function visibleItems(scopes, page) {
  if (!capabilities(scopes).canBrowse) return [];
  const items = page && Array.isArray(page.items) ? page.items : [];
  return items.filter(
    (item) => item && item.reference && typeof item.reference.id === 'string' && item.reference.id,
  );
}

/**
 * Filter namespaces to the caller's own tenant.
 *
 * A namespace switcher must not offer a tenant the principal cannot read: the
 * gateway would refuse the request, and offering it anyway trains an operator to
 * distrust the UI.
 *
 * @param {string} tenantId
 * @param {string[]} namespaces
 * @returns {string[]}
 */
export function allowedNamespaces(tenantId, namespaces) {
  const list = Array.isArray(namespaces) ? namespaces : [];
  return list.filter((namespace) => {
    const trimmed = String(namespace).replace(/\/+$/, '');
    return trimmed === tenantId || trimmed.startsWith(`${tenantId}/`);
  });
}
