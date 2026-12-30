// DOM wiring for the studio.
//
// This file owns *behaviour*, never markup: it calls the pure modules and hands
// their output to the renderer. The split is what lets the interesting logic
// (etag handling, diffing, permissions, escaping) be tested without a browser.

import { createClient, newRequestId } from './api.js';
import { capabilities, DEFAULT_DEV_SCOPES } from './permissions.js';
import { diffRevisions } from './diff.js';
import { applyDecision, reviewInput, reviewModel } from './review.js';
import {
  applyAccounts,
  applyUsers,
  canUseAdmin,
  keyIssueInput,
  selectAdminAccount,
  validateAccountCreate,
  validateKeyRevoke,
  validateUserCreate,
  validateUserFreeze,
} from './admin.js';
import {
  applyDocuments,
  applyJobs,
  applyJobRun,
  applyGatewayResources,
  applyGatewayUpstream,
  applyGatewayUpstreamDelete,
  applyGatewayUpstreamTest,
  applyGatewayProfile,
  applyGatewayProfileDelete,
  applyGatewayKey,
  applyGatewayKeyRevoke,
  markGatewayResourceAction,
  applyNamespaceGrep,
  applyNamespaceLs,
  applyNamespaceTree,
  applyNamespaceWrite,
  applySkills,
  JOB_KINDS,
  namespaceRefFromUri,
  selectDocument,
  selectJob,
  selectSkill,
  validateGrepPattern,
  validateJobRun,
  validateNamespaceResourceUri,
  validateNamespaceUri,
} from './domains.js';
import {
  applyAclGroups,
  applyAclMembers,
  applyCompile,
  applyLogs,
  applyMetrics,
  applyStorage,
  applyWatches,
  compileInput,
  logPageBounds,
  logsInput,
  markAclGrantRevoked,
  recordAclGrant,
  selectAclGroup,
  validateAclGrant,
  watchInput,
} from './workbench.js';
import {
  applyGatewayKeys,
  applyOauthClients,
  applySave,
  applySearch,
  applySessions,
  applyTreePage,
  createState,
  editDraft,
  editInput,
  forgetGatewayKeySecret,
  forgetGatewayResourceSecret,
  // Aliased: the local click wrapper below is named `forgetOauthSecret` (it
  // mirrors the `forget-oauth-secret` action); importing the state transition
  // under that same name would shadow it and make the wrapper recurse into
  // itself. See the regression test in dom-assets.test.js.
  forgetOauthSecret as forgetOauthSecretState,
  isDirty,
  markChatBusy,
  memoryEtag,
  recordChatTurn,
  rememberGatewayKeySecret,
  rememberGatewayResourceSecret,
  rememberOauthSecret,
  resetTree,
  resolveConflictByKeepingDraft,
  resolveConflictByReload,
  selectMemory,
  selectSession,
  selectWorkingBlock,
  setPendingCode,
  setView,
  applyKanban,
  selectKanbanBoard,
  getSelectedKanbanBoard,
  armKanbanTransition,
  confirmKanbanTransition,
} from './state.js';
import {
  pkceChallenge,
  pkceVerifier,
  validateChatMessage,
  validateOauthClient,
  validateTokenExchange,
  validateVerifyToken,
} from './consent.js';
import { NAV } from './nav.js';
import {
  applyEvictionPlan,
  applyMemoryList,
  applySessionCommit,
  applySessionDeletion,
  applyPrivacyActivate,
  applyPrivacyGet,
  applyPrivacyScan,
  applyPrivacyUpsert,
  applyTurnReceipt,
  applyRecallPolicySet,
  applyRuleCompile,
  applyRuleSearch,
  applyWorkingList,
  applyWorkingPut,
  applyWorkingRemove,
  applyProcedureOutcome,
  applyProcedureRegister,
  applyProcedureReview,
  applyConsolidationJob,
  applyConsolidationTrigger,
  applyBudget,
  applyReconsolidationWindow,
  applyReconsolidationReceipt,
  applyRequirementsList,
  applyRequirementReview,
  canAnalyzeDocuments,
  canDeleteSessions,
  canEvaluateEviction,
  canForgetMemory,
  canIngestDocuments,
  canManageSessions,
  canManageSkills,
  canManageRules,
  canManageWorking,
  canManageProcedure,
  canRegisterSkill,
  canReadPrivacy,
  canSearchRules,
  canRemoveSources,
  canWritePrivacy,
  canReviewMemory,
  canReviewProcedure,
  canReviewRequirements,
  canListRequirements,
  canExtractRequirements,
  canUseMemoryForms,
  chatTurnKey,
  docBatchSetTagsInput,
  docIngestInput,
  docParsePreviewInput,
  docRemoveInput,
  docReindexInput,
  docSearchInput,
  docSetAttrsInput,
  docSetTagsInput,
  evaluateEvictionInput,
  buildGenericInput,
  genericInvokeKey,
  parseConfigValue,
  getIngestJobInput,
  memoryCodeLinkInput,
  memoryCodeUnlinkInput,
  memoryEpisodeInput,
  memoryFactInput,
  memoryForgetInput,
  memoryListInput,
  memoryValidityInput,
  privacyActivateInput,
  privacyGetInput,
  privacyScanInput,
  privacyUpsertInput,
  recallPolicySetInput,
  requirementReviewInput,
  requirementsExtractInput,
  requirementsListInput,
  ruleCompileInput,
  ruleSearchInput,
  procedureOutcomeInput,
  procedureRegisterInput,
  procedureReviewInput,
  consolidateInput,
  getConsolidationJobInput,
  getBudgetInput,
  beginReconsolidationInput,
  commitReconsolidationInput,
  sessionAppendInput,
  sessionCommitInput,
  sessionDeleteInput,
  skillAuditInput,
  skillCreateInput,
  skillFindInput,
  skillRegisterInput,
  skillValidateInput,
  typedIdConfirm,
  workingListInput,
  workingPutInput,
  workingRemoveInput,
  validateDocAttrs,
  validateDocBatchTags,
  validateDocIngest,
  validateDocParsePreview,
  validateDocRemove,
  validateDocReindex,
  validateDocSearch,
  validateDocTags,
  validateEviction,
  validateMemoryCodeLink,
  validateMemoryCodeUnlink,
  validateMemoryEpisode,
  validateMemoryFact,
  validateMemoryValidity,
  validatePrivacyActivate,
  validatePrivacyGet,
  validatePrivacyScan,
  validatePrivacyUpsert,
  validateRecallPolicySet,
  validateRuleCompile,
  validateRuleSearch,
  validateSessionAppend,
  validateSessionCommit,
  validateSessionDelete,
  validateSkillAudit,
  validateSkillCreate,
  validateSkillFind,
  validateSkillRegister,
  validateSkillValidate,
  validateWorkingPut,
  validateWorkingRemove,
  validateProcedureOutcome,
  validateProcedureRegister,
  validateProcedureReview,
  validateConsolidate,
  validateGetConsolidationJob,
  validateGetBudget,
  validateBeginReconsolidation,
  validateCommitReconsolidation,
  validateRequirementsList,
  validateRequirementsExtract,
  validateRequirementReview,
  applyTemplateGet,
  applyTemplateList,
  applyTemplateMutation,
  templateDeleteInput,
  templateGetInput,
  templateListInput,
  templatePublishInput,
  validateTemplateDelete,
  validateTemplateGet,
  validateTemplateList,
  validateTemplatePublish,
  applySnapshotLog,
  applySnapshotVersions,
  applySnapshotShow,
  applySnapshotDiff,
  applySnapshotDiffPaths,
  applySnapshotCommit,
  applySnapshotRestore,
  applySnapshotIgnoreRules,
  snapshotLogInput,
  snapshotVersionsInput,
  snapshotShowInput,
  snapshotDiffInput,
  snapshotDiffPathsInput,
  snapshotCommitInput,
  snapshotRestoreInput,
  snapshotIgnoreRulesInput,
  validateSnapshotLog,
  validateSnapshotVersions,
  validateSnapshotShow,
  validateSnapshotDiff,
  validateSnapshotDiffPaths,
  validateSnapshotCommit,
  validateSnapshotRestore,
  validateSnapshotIgnoreRules,
  kanbanBoardListInput,
  kanbanCardGetInput,
  kanbanBoardCreateInput,
  kanbanCardCreateInput,
  kanbanCardTransitionInput,
  validateKanbanBoardList,
  validateKanbanCardGet,
  validateKanbanBoardCreate,
  validateKanbanCardCreate,
  validateKanbanCardTransition,
} from './assets.js';
import { renderStudio } from './render.js';

/**
 * Where the page gets its identity. The server serves the page and the API
 * from the same origin, so an empty `baseUrl` means "same origin" (the
 * serverless case: the page was opened at the gateway that also serves it).
 * `window.UKMA_STUDIO` is a supported injection override (tests, embeds) —
 * the server itself does not inject it; the real identity comes from
 * `loadConfig()` via `GET /studio/config.json`. Query parameters are the
 * fallback for a hand-opened page.
 *
 * @param {any} win
 * @returns {{tenantId: string, projectId: string, principalId: string, scopes: string[], baseUrl: string, agentId: string, studioSessionId: string}}
 */
export function readConfig(win = globalThis) {
  const injected = win.UKMA_STUDIO ?? {};
  // `win.URLSearchParams` is the window's own class; fall back to the
  // global for a hand-opened page where the window object is partial.
  const paramsCtor = win.URLSearchParams ?? URLSearchParams;
  const params = new paramsCtor(win.location?.search ?? '');
  return {
    tenantId: injected.tenantId ?? params.get('tenant') ?? 'default',
    projectId: injected.projectId ?? params.get('project') ?? 'default',
    principalId: injected.principalId ?? params.get('principal') ?? 'anonymous',
    // A standalone local open (no injection, no `?scopes=`) acts as the full
    // console: the development gateway trusts the envelope, so the declared
    // scopes are the granted ones (see DEFAULT_DEV_SCOPES). An explicit
    // injection — even an empty one — or a non-empty `?scopes=` still wins.
    scopes:
      injected.scopes ??
      (() => {
        const fromQuery = (params.get('scopes') ?? '').split(',').filter(Boolean);
        return fromQuery.length ? fromQuery : DEFAULT_DEV_SCOPES;
      })(),
    baseUrl: injected.baseUrl ?? '',
    /**
     * The stable sandbox scope the studio writes under and reads back with
     * (fix for the "write hardcodes / read sends bare tenant+project"
     * mismatch). `agent` and `studio_session` are settable in the boot query
     * so an embed or test can pin the sandbox; the defaults are stable across
     * reloads so the studio can read back what it wrote.
     */
    agentId: injected.agentId ?? params.get('agent') ?? 'web-studio',
    studioSessionId: injected.studioSessionId ?? params.get('studio_session') ?? 'studio',
    /** The deep-linked session (Track C item 3): opened at boot. */
    session: injected.session ?? params.get('session') ?? '',
    /**
     * T5.3 (optional): a deep-linked asset family + a record within it, opened
     * at boot. `asset` names the family (memory|sessions|documents|skills|jobs|
     * working) and `id` the record (a skill's `id` is its name).
     */
    asset: injected.asset ?? params.get('asset') ?? '',
    id: injected.id ?? params.get('id') ?? '',
    /**
     * The page a multi-page studio boots onto. Empty boots onto the
     * dashboard; an unknown id lands on the dashboard too (I-4: a bad id
     * can never break the render).
     */
    view: injected.view ?? params.get('view') ?? '',
  };
}

/**
 * T5.3 (optional): resolve a deep-linked asset family + record.
 *
 * Given the boot config (with `asset` + `id`), the current capabilities, and
 * the per-family dispatch table (each entry: `{ gate, run(id) }`), decide what
 * to do:
 *   - `asset` absent → null (nothing to do; no flash).
 *   - `asset` present but no `id` → `{ code: 'UNKNOWN', message }` (a missing
 *     id is an honest "needs an id" notice).
 *   - `asset` not in the dispatch table → `{ code: 'UNKNOWN', message }` (an
 *     unrecognized family is honest, per I-4).
 *   - the family's gate (a capability) is false → `{ code: 'FORBIDDEN',
 *     message }` (a family the current scopes do not offer is honest, per I-4).
 *   - otherwise → `{ run: () => Promise<void> }` — the caller awaits run() to
 *     open/select the record.
 *
 * Pure: it only inspects its arguments and returns the decision; the actual
 * open/select (and any state update) lives in the dispatch entries the caller
 * provides.
 */
export const resolveAssetDeepLink = (config, caps, dispatch) => {
  const family = config.asset;
  if (!family) return null;
  const id = config.id;
  if (!id) {
    return { code: 'UNKNOWN', message: 'an "asset" deep link needs an "id" parameter' };
  }
  const entry = dispatch[family];
  if (!entry) {
    return { code: 'UNKNOWN', message: `unknown asset deep link family: ${family}` };
  }
  if (!entry.gate) {
    return {
      code: 'FORBIDDEN',
      message: `the "${family}" family is not offered with the current capabilities`,
    };
  }
  return { run: () => entry.run(id) };
};

/**
 * Identity the server can provide for a studio page (M9-S12-T10).
 *
 * A browser cannot send an API key it does not have, so the server exposes the
 * already-authenticated identity at `/studio/config.json`. When the page was
 * opened by hand (no injection, no server) the query-parameter fallback stands.
 *
 * @param {any} win
 * @param {object} options
 * @returns {Promise<{tenantId: string, projectId: string, principalId: string, scopes: string[], baseUrl: string}>}
 */
export async function loadConfig(win = globalThis, options = {}) {
  const config = readConfig(win);
  if (win.UKMA_STUDIO) return config;
  const fetchImpl = options.fetchImpl ?? win.fetch;
  if (typeof fetchImpl !== 'function') return config;
  try {
    // A hand-opened page carries its deep link in the URL's query string, but
    // a relative `config.json` fetch drops it — the server's query-parameter
    // fallback (M9-S12-T10) only sees what this request sends. Forward the
    // page's query verbatim so the server can resolve the same identity.
    const search = (win.location?.search ?? '').trim();
    const configUrl = search
      ? `config.json${search.startsWith('?') ? '' : '?'}${search}`
      : 'config.json';
    const response = await fetchImpl(configUrl, {
      headers: { accept: 'application/json' },
    });
    if (!response?.ok) return config;
    const body = await response.json();
    return {
      ...config,
      tenantId: body.tenant_id ?? config.tenantId,
      projectId: body.project_id ?? config.projectId,
      principalId: body.principal_id ?? config.principalId,
      // An empty echo (a hand-opened page: the server has no `?scopes=` to
      // echo) must not clobber the standalone console default — only a
      // non-empty resolved scope list is a real identity signal.
      scopes: Array.isArray(body.scopes) && body.scopes.length ? body.scopes : config.scopes,
    };
  } catch {
    return config;
  }
}

/**
 * The kind of a record, from the result list. `memory.retrieve` needs it, and the
 * studio already knows it for every row it rendered.
 *
 * @param {object} state
 * @param {string} id
 * @returns {string}
 */
export function inferKind(state, id) {
  const found = state.items.find((item) => item.reference?.id === id);
  if (found?.kind) return found.kind;
  if (state.selected?.reference?.id === id && state.selected.kind) return state.selected.kind;
  return 'episodic';
}

/**
 * Wire the studio to a document.
 *
 * @param {Document} doc
 * @param {object} [options]
 * @returns {Promise<{state: object, destroy: () => void}>}
 */
export async function start(doc, options = {}) {
  const win = options.win ?? globalThis;
  const config = await loadConfig(win, options);
  const who = {
    tenantId: config.tenantId,
    projectId: config.projectId,
    principalId: config.principalId,
    baseUrl: config.baseUrl,
    agentId: config.agentId,
    studioSessionId: config.studioSessionId,
  };
  const client =
    options.client ??
    createClient({
      baseUrl: config.baseUrl,
      context: {
        tenantId: config.tenantId,
        projectId: config.projectId,
        principalId: config.principalId,
        scopes: config.scopes,
        // The stable sandbox scope (agent + session) is injected into every
        // request context so reads carry the same scope the writes use —
        // without it a sandbox-scoped read (episodic/working/procedural)
        // could never see what this studio wrote.
        agentId: config.agentId,
        sessionId: config.studioSessionId,
      },
      fetchImpl: options.fetchImpl,
    });

  let state = {
    ...createState({ scopes: config.scopes }),
    plan: false,
    // MAPI-31: the admin console widens reads to the tenant/project only when
    // it has been granted the elevated scope. The flag follows the grant — a
    // console without `memory:tenant_admin` stays strictly sandboxed (§26.4).
    tenantWide: config.scopes.includes('memory:tenant_admin'),
  };
  if (config.view) state = setView(state, config.view);
  let health = null;
  let extraction = null;
  let diff = null;

  const root = doc.getElementById('studio');

  const paint = () => {
    root.innerHTML = renderStudio(state, {
      who,
      health,
      extraction: extraction
        ? { id: extraction.id, model: reviewModel({ entries: extraction.entries }) }
        : null,
      diff,
    });
  };

  const flash = (code, message) => {
    state = { ...state, phase: 'error', error: { code, message } };
    paint();
  };

  const loadHealth = async () => {
    const result = await client.call('system.metrics', {});
    if (result.ok) {
      health = result.data?.memory_health ?? null;
      state = applyMetrics(state, result.data ?? {});
    }
  };

  const loadSessions = async () => {
    const result = await client.call('memory.session_list', {
      state: null,
      page: { cursor: null, limit: 50 },
    });
    if (!result.ok) return;
    state = applySessions(state, result.data);
  };

  const openSession = async (sessionId) => {
    const result = await client.call('memory.session_get', {
      session_id: sessionId,
      include_turns: true,
    });
    if (!result.ok) {
      if (result.error.code === 'NOT_FOUND') {
        // A session that is not created yet is a legitimate state, not an
        // error: `memory.session_append` auto-creates the `SessionRecord`
        // on the first append. Open a stub so the console zone renders and
        // the user can append (which creates the session) and then commit —
        // this is the full append → commit → get chain the studio needs.
        state = selectSession(state, {
          session_id: sessionId,
          state: 'open',
          turn_count: 0,
          turns: [],
          etag: null,
          updated_at: null,
        });
        flash(
          'NOT_FOUND',
          `Session "${sessionId}" is not created yet — append a turn to create it.`,
        );
      } else {
        flash(result.error.code, result.error.message);
      }
      paint();
      return;
    }
    state = selectSession(state, result.data);
    paint();
  };

  const loadTreePage = async (cursor) => {
    const input = {
      kinds: [],
      page: { cursor, limit: 50 },
    };
    if (state.tenantWide) input.tenant_wide = true;
    const result = await client.call('memory.list', input);
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = applyTreePage(state, result.data);
    paint();
  };

  const resetAndLoadTree = async () => {
    state = resetTree(state);
    await loadTreePage(null);
  };

  const search = async (query, plan) => {
    const searchQuery = {
      query,
      kinds: [],
      max_results: 25,
      detail: 'summary',
      max_tokens: 20000,
      plan,
    };
    if (state.tenantWide) searchQuery.tenant_wide = true;
    const result = await client.call('memory.search', { query: searchQuery });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = { ...applySearch(state, result.data, query), plan };
    paint();
  };

  const retrieve = (id) => {
    const item = [...(state.items ?? []), ...(state.treeItems ?? [])].find(
      (candidate) => candidate?.reference?.id === id,
    );
    const reference =
      state.selected?.reference?.id === id ? state.selected.reference : item?.reference;
    const revision = reference?.revision ?? item?.version ?? reference?.etag;
    return client.call('memory.retrieve', {
      memory: {
        id,
        kind: reference?.kind ?? item?.kind ?? inferKind(state, id),
        revision,
      },
      detail: 'full',
      max_tokens: 20000,
    });
  };

  const select = async (id) => {
    const result = await retrieve(id);
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = selectMemory(state, result.data);
    diff = null;
    paint();
  };

  const save = async () => {
    const prepared = editInput(state);
    if (!prepared) {
      // The record was read without an observable revision (or nothing is
      // selected at all). A silent return here made the Save button look
      // inert; name the refusal instead (Finding #5).
      flash('INVALID_ARGUMENT', 'no revision was read for this record; reload it before saving');
      return;
    }
    if (!capabilities(state.scopes).canEdit) {
      flash('FORBIDDEN', 'editing needs memory:write');
      return;
    }
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('memory.update_revision', prepared.input, {
      expectedEtag: prepared.expectedEtag,
      idempotencyKey: `studio-save-${prepared.expectedEtag}`,
    });
    state = await applySave(state, result, async (memoryId) => retrieve(memoryId));
    await loadHealth();
    diff = null;
    paint();
  };

  const showDiff = () => {
    if (!state.selected) return;
    // Compare what was read with what is drafted: the studio shows the pending
    // change before it is written.
    diff = {
      sections: diffRevisions(
        { summary: state.selected.summary ?? '', content: state.selected.content ?? '' },
        { summary: state.draft?.summary ?? '', content: state.draft?.content ?? '' },
      ),
      labels: { before: 'as read', after: 'as drafted' },
    };
    paint();
  };

  const openExtraction = async (extractionId) => {
    const result = await client.call('memory.diff', { extraction_id: extractionId });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    extraction = { id: extractionId, entries: result.data?.entries ?? [] };
    state = setView(state, 'review');
    diff = null;
    paint();
  };

  const decide = async (extractionId, proposalId, accept) => {
    const input = reviewInput(extractionId, { proposalId, accept });
    const result = await client.call('memory.review_extraction', input, {
      idempotencyKey: `studio-review-${extractionId}-${proposalId}-${accept}`,
    });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    extraction = {
      id: extractionId,
      entries: applyDecision(extraction.entries, proposalId, accept),
    };
    paint();
  };

  // S12-A domain loaders. Each is offered only to a principal whose scope can
  // back it; the gateway is the authority either way.
  const caps = capabilities(state.scopes);

  const loadDocuments = async () => {
    if (!caps.canBrowseDocuments) return;
    const result = await client.call('document.list_doc_sources', {
      page: { cursor: null, limit: 50 },
    });
    if (!result.ok) return;
    state = applyDocuments(state, result.data ?? {});
  };

  const openDocument = async (documentId) => {
    const result = await client.call('document.get_document', {
      document_id: documentId,
      include_blocks: true,
      page: { cursor: null, limit: 50 },
    });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = selectDocument(state, result.data);
    paint();
  };

  const loadSkills = async () => {
    if (!caps.canBrowse) return;
    const result = await client.call('memory.skill_list', {
      page: { cursor: null, limit: 50 },
    });
    if (!result.ok) return;
    state = applySkills(state, result.data ?? {});
  };

  const loadDirectSkills = async () => {
    if (!caps.canReadSkills) return;
    const result = await client.call('skill.list', {});
    if (!result.ok) return;
    state = { ...state, directSkills: Array.isArray(result.data) ? result.data : [] };
  };

  const openSkill = async (name) => {
    const result = await client.call('memory.skill_get', { name });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = selectSkill(state, result.data);
    paint();
  };

  const openDirectSkill = async (skillId) => {
    const result = await client.call('skill.read', { skill_id: skillId });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = { ...state, selectedDirectSkill: result.data ?? null };
    paint();
  };

  const loadJobs = async () => {
    if (!caps.canReadSystem) return;
    const result = await client.call('system.list_jobs', { limit: 50 });
    if (!result.ok) return;
    state = applyJobs(state, result.data ?? {});
  };

  // The jobs console: run + cancel. Both are gated by `system:manage`
  // (∧ `system:read`, the explicit `canManageJobs` conjunction). A
  // precondition failure (e.g. `JOB_NOT_CANCELLABLE`) is shown as-is (V-8).
  const jobsNote = (op, result, okMessage) =>
    consoleNote('jobsLastAction', op, result, okMessage);

  const jobRun = async (form) => {
    if (!caps.canManageJobs) return;
    const kind = String(form?.querySelector('[name="kind"]')?.value ?? '').trim();
    const invalid = validateJobRun({ kind });
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    state = { ...state, phase: 'saving' };
    paint();
    // A kind this build cannot run is `CAPABILITY_UNAVAILABLE`, never a
    // silent success; the server's error is shown as-is (V-8).
    const result = await client.call(
      'system.run_job',
      { kind },
      { idempotencyKey: `studio-run-job-${kind}-t${Date.now()}` },
    );
    if (result.ok) {
      state = applyJobRun(state, result);
      state = { ...state, phase: 'idle' };
      paint();
    } else {
      state = { ...state, phase: 'idle' };
      paint();
      flash(result.error.code, result.error.message);
    }
    jobsNote('system.run_job', result, `job ${kind} ran`);
  };

  let jobCancelArmTimer = null;
  const jobCancel = async (form) => {
    if (!caps.canManageJobs) return;
    const jobId = String(state.selectedJob?.job_id ?? '').trim();
    if (!jobId) {
      flash('INVALID_ARGUMENT', 'select a job to cancel');
      return;
    }
    const armed = state.assets.jobCancelArmed;
    if (!armed || armed.id !== jobId) {
      if (jobCancelArmTimer) {
        win.clearTimeout(jobCancelArmTimer);
        jobCancelArmTimer = null;
      }
      state = {
        ...state,
        assets: {
          ...state.assets,
          jobCancelArmed: { id: jobId, until: Date.now() + 30000 },
        },
      };
      paint();
      jobCancelArmTimer = win.setTimeout(() => {
        jobCancelArmTimer = null;
        state = { ...state, assets: { ...state.assets, jobCancelArmed: null } };
        paint();
      }, 30000);
      return;
    }
    const data = new win.FormData(form);
    if (!typedIdConfirm(String(data.get('confirmId') ?? ''), jobId)) {
      flash('INVALID_ARGUMENT', 'type the job id to confirm the cancellation');
      return;
    }
    if (jobCancelArmTimer) {
      win.clearTimeout(jobCancelArmTimer);
      jobCancelArmTimer = null;
    }
    state = {
      ...state,
      assets: { ...state.assets, jobCancelArmed: null },
      phase: 'saving',
    };
    paint();
    const result = await client.call(
      'system.cancel_job',
      { job_id: jobId },
      { idempotencyKey: `studio-cancel-job-${jobId}-t${Date.now()}` },
    );
    if (result.ok) {
      state = { ...state, phase: 'idle' };
      paint();
    } else {
      state = { ...state, phase: 'idle' };
      paint();
      flash(result.error.code, result.error.message);
    }
    jobsNote('system.cancel_job', result, `job ${jobId} cancelled`);
  };

  const nsForm = () => root.querySelector('[data-form="namespace-ns"]');

  const namespaceLs = async (form) => {
    const uri = form?.querySelector('[name="uri"]')?.value ?? '';
    const invalid = validateNamespaceUri(uri);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call('system.namespace_ls', {
      uri,
      limit: 50,
    });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = applyNamespaceLs(state, result.data ?? {});
    paint();
  };

  const namespaceTree = async () => {
    const form = nsForm();
    const uri = form?.querySelector('[name="uri"]')?.value ?? '';
    const invalid = validateNamespaceUri(uri);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const depth = Number(form?.querySelector('[name="depth"]')?.value ?? 2);
    const result = await client.call('system.namespace_tree', {
      uri,
      depth: Number.isFinite(depth) ? Math.max(1, Math.min(4, Math.trunc(depth))) : 2,
    });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = applyNamespaceTree(state, result.data ?? {});
    paint();
  };

  const namespaceGrep = async (form) => {
    const uri = nsForm()?.querySelector('[name="uri"]')?.value ?? '';
    const pattern = form?.querySelector('[name="pattern"]')?.value ?? '';
    const invalid = validateNamespaceUri(uri) ?? validateGrepPattern(pattern);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call('system.namespace_grep', {
      uri,
      pattern,
      limit: 50,
    });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = applyNamespaceGrep(state, result.data ?? {});
    paint();
  };

  // ── T3.4: the seven `ukma://` namespace write forms ─────────────
  // Every write is gated by `namespace:write ∧ namespace:read`
  // (the explicit conjunction in `canManageNamespaceWrites`).
  const namespaceWriteGate = () => {
    if (!caps.canManageNamespaceWrites) {
      flash('FORBIDDEN', 'You need namespace:write and namespace:read.');
      return false;
    }
    return true;
  };

  const namespaceWrite = async (form) => {
    if (!namespaceWriteGate()) return;
    const uri = (form.querySelector('[name="uri"]')?.value ?? '').trim();
    const contentRef = (form.querySelector('[name="content_ref"]')?.value ?? '').trim();
    const expectedEtag = (form.querySelector('[name="expected_etag"]')?.value ?? '').trim();
    const invalid =
      validateNamespaceResourceUri(uri) ??
      (contentRef ? null : 'content_ref is required');
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call(
      'namespace.write',
      {
        resource: namespaceRefFromUri(uri),
        content_ref: contentRef,
        ...(expectedEtag ? { expected_etag: expectedEtag } : {}),
      },
      {
        idempotencyKey: `studio-namespace-write-${newRequestId()}`,
        expectedEtag,
      },
    );
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = applyNamespaceWrite(state, result, 'write');
    paint();
  };

  const namespaceEdit = async (form) => {
    if (!namespaceWriteGate()) return;
    const uri = (form.querySelector('[name="uri"]')?.value ?? '').trim();
    const oldString = form.querySelector('[name="old_string"]')?.value ?? '';
    const newString = form.querySelector('[name="new_string"]')?.value ?? '';
    const replaceAll = !!form.querySelector('[name="replace_all"]')?.checked;
    const expectedEtag = (form.querySelector('[name="expected_etag"]')?.value ?? '').trim();
    const invalid =
      validateNamespaceResourceUri(uri) ??
      (oldString.trim() ? null : 'old_string is required');
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call(
      'namespace.edit',
      {
        resource: namespaceRefFromUri(uri),
        old_string: oldString,
        new_string: newString,
        replace_all: replaceAll,
        ...(expectedEtag ? { expected_etag: expectedEtag } : {}),
      },
      {
        idempotencyKey: `studio-namespace-edit-${newRequestId()}`,
        expectedEtag,
      },
    );
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = applyNamespaceWrite(state, result, 'edit');
    paint();
  };

  const namespaceMkdir = async (form) => {
    if (!namespaceWriteGate()) return;
    const uri = (form.querySelector('[name="uri"]')?.value ?? '').trim();
    const expectedEtag = (form.querySelector('[name="expected_etag"]')?.value ?? '').trim();
    const invalid = validateNamespaceResourceUri(uri);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call(
      'namespace.mkdir',
      {
        resource: namespaceRefFromUri(uri),
        ...(expectedEtag ? { expected_etag: expectedEtag } : {}),
      },
      {
        idempotencyKey: `studio-namespace-mkdir-${newRequestId()}`,
        expectedEtag,
      },
    );
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = applyNamespaceWrite(state, result, 'mkdir');
    paint();
  };

  const namespaceSetAttrs = async (form) => {
    if (!namespaceWriteGate()) return;
    const uri = (form.querySelector('[name="uri"]')?.value ?? '').trim();
    const attrsRaw = form.querySelector('[name="attrs"]')?.value ?? '';
    const expectedEtag = (form.querySelector('[name="expected_etag"]')?.value ?? '').trim();
    const invalid = validateNamespaceResourceUri(uri);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const attrs = {};
    for (const line of attrsRaw.split('\n')) {
      const idx = line.indexOf('=');
      if (idx > 0) {
        const key = line.slice(0, idx).trim();
        if (key) attrs[key] = line.slice(idx + 1);
      }
    }
    const result = await client.call(
      'namespace.set_attrs',
      {
        resource: namespaceRefFromUri(uri),
        attrs,
        ...(expectedEtag ? { expected_etag: expectedEtag } : {}),
      },
      {
        idempotencyKey: `studio-namespace-set-attrs-${newRequestId()}`,
        expectedEtag,
      },
    );
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = applyNamespaceWrite(state, result, 'set_attrs');
    paint();
  };

  const namespaceMove = async (form) => {
    if (!namespaceWriteGate()) return;
    const source = (form.querySelector('[name="source"]')?.value ?? '').trim();
    const target = (form.querySelector('[name="target"]')?.value ?? '').trim();
    const expectedEtag = (form.querySelector('[name="expected_etag"]')?.value ?? '').trim();
    const invalid =
      validateNamespaceResourceUri(source) ?? validateNamespaceResourceUri(target);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call(
      'namespace.move',
      {
        source: namespaceRefFromUri(source),
        target: namespaceRefFromUri(target),
        ...(expectedEtag ? { expected_etag: expectedEtag } : {}),
      },
      {
        idempotencyKey: `studio-namespace-move-${newRequestId()}`,
        expectedEtag,
      },
    );
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = applyNamespaceWrite(state, result, 'move');
    paint();
  };

  const namespaceCopy = async (form) => {
    if (!namespaceWriteGate()) return;
    const source = (form.querySelector('[name="source"]')?.value ?? '').trim();
    const target = (form.querySelector('[name="target"]')?.value ?? '').trim();
    const expectedEtag = (form.querySelector('[name="expected_etag"]')?.value ?? '').trim();
    const invalid =
      validateNamespaceResourceUri(source) ?? validateNamespaceResourceUri(target);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call(
      'namespace.copy',
      {
        source: namespaceRefFromUri(source),
        target: namespaceRefFromUri(target),
        ...(expectedEtag ? { expected_etag: expectedEtag } : {}),
      },
      {
        idempotencyKey: `studio-namespace-copy-${newRequestId()}`,
        expectedEtag,
      },
    );
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = applyNamespaceWrite(state, result, 'copy');
    paint();
  };

  // T3.4: the remove is armed by a typed-URI guard (the confirm field must
  // repeat the full resource URI before the op is sent).
  const namespaceRemove = async (form) => {
    if (!namespaceWriteGate()) return;
    const uri = (form.querySelector('[name="uri"]')?.value ?? '').trim();
    const confirmUri = (form.querySelector('[name="confirm_uri"]')?.value ?? '').trim();
    const expectedEtag = (form.querySelector('[name="expected_etag"]')?.value ?? '').trim();
    const invalid =
      validateNamespaceResourceUri(uri) ??
      (confirmUri === uri ? null : 'Type the full URI in the confirm field to arm the remove.');
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call(
      'namespace.remove',
      {
        resource: namespaceRefFromUri(uri),
        ...(expectedEtag ? { expected_etag: expectedEtag } : {}),
      },
      {
        idempotencyKey: `studio-namespace-remove-${newRequestId()}`,
        expectedEtag,
      },
    );
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = applyNamespaceWrite(state, result, 'remove');
    paint();
  };

  const loadAccounts = async () => {
    if (!canUseAdmin(state.scopes)) return;
    const result = await client.call('system.account_list', {});
    if (!result.ok) return;
    state = applyAccounts(state, result.data ?? {});
  };

  const openAccount = async (accountId) => {
    state = selectAdminAccount(state, accountId);
    const result = await client.call('system.user_list', { account_id: accountId });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = applyUsers(state, result.data ?? {});
    paint();
  };

  // S12-A workbench loaders: monitoring, request logs and resource watches.
  const loadStorage = async () => {
    if (!caps.canReadSystem) return;
    const result = await client.call('system.storage_status', { target: 'all' });
    if (!result.ok) return;
    state = applyStorage(state, result.data ?? {});
  };

  const loadLogs = async (fields = {}, offset = 0) => {
    if (!caps.canSeeLogs) return;
    const prepared = logsInput({ ...fields, offset });
    if (prepared.error) {
      flash('INVALID_ARGUMENT', prepared.error);
      return;
    }
    const result = await client.call('gateway.logs', prepared.input);
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = applyLogs(state, result.data ?? {}, fields);
  };

  const loadWatches = async () => {
    if (!caps.canBrowseDocuments) return;
    const result = await client.call('document.watch_list', {});
    if (!result.ok) return;
    state = applyWatches(state, result.data ?? {});
  };

  // P4: the gateway-resources read area (overview + the three lists). Each
  // read is independent, so they run in parallel and a single failure degrades
  // to an empty list rather than blocking the whole console.
  const loadGatewayResources = async () => {
    if (!caps.canSeeLogs) return;
    const [ov, ups, pfs, kys] = await Promise.all([
      client.call('gateway.overview', {}),
      client.call('gateway.upstream_list', {}),
      client.call('gateway.profile_list', {}),
      client.call('gateway.key_list', {}),
    ]);
    state = applyGatewayResources(state, {
      overview: ov.ok ? ov.data ?? null : null,
      upstreams: ups.ok ? ups.data?.upstreams ?? [] : [],
      profiles: pfs.ok ? pfs.data?.profiles ?? [] : [],
      keys: kys.ok ? kys.data?.keys ?? [] : [],
    });
  };

  // P4: the gateway-resources actions. Reads need gateway:read; the mutations
  // need gateway:write ∧ gateway:read (the explicit canManageGateway); the
  // purge needs the separate gateway:admin (canPurgeGateway). The delete and
  // revoke actions are armed (two-step, 30s); the purge is armed + typed.
  const gwNote = (op, result, okMessage) => {
    state = markGatewayResourceAction(state, op, result, okMessage);
  };

  const gwArm = (key, id) => ({
    ...state,
    gatewayResources: {
      ...state.gatewayResources,
      [key]: id === undefined
        ? { until: Date.now() + 30_000 }
        : { id, until: Date.now() + 30_000 },
    },
  });

  const gwSplitList = (value) =>
    String(value ?? '')
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);

  const upstreamCreate = async (form) => {
    if (!caps.canManageGateway) return;
    const data = new win.FormData(form);
    const identifier = String(data.get('identifier') ?? '').trim();
    const baseUrl = String(data.get('base_url') ?? '').trim();
    if (!identifier || !baseUrl) {
      flash('INVALID_ARGUMENT', 'an upstream needs an identifier and a base url');
      return;
    }
    const apiKey = String(data.get('api_key') ?? '').trim();
    // Every registry write requires an idempotency key (K5 browser test:
    // without one the gateway answers 400 INVALID_SCHEMA).
    const result = await client.call(
      'gateway.upstream_create',
      {
        identifier,
        base_url: baseUrl,
        api_key: apiKey || undefined,
        model_aliases: gwSplitList(data.get('model_aliases')),
        capability_tags: gwSplitList(data.get('capability_tags')),
      },
      { idempotencyKey: `studio-gw-upstream-create-${identifier}-${Date.now()}` },
    );
    gwNote('gateway.upstream_create', result, `upstream ${identifier} created`);
    if (result.ok) state = applyGatewayUpstream(state, result.data?.upstream);
    paint();
  };

  const upstreamUpdate = async (form) => {
    if (!caps.canManageGateway) return;
    const data = new win.FormData(form);
    const identifier = String(data.get('identifier') ?? '').trim();
    if (!identifier) {
      flash('INVALID_ARGUMENT', 'an update needs an identifier');
      return;
    }
    const result = await client.call(
      'gateway.upstream_update',
      {
        identifier,
        model_aliases: gwSplitList(data.get('model_aliases')),
        capability_tags: gwSplitList(data.get('capability_tags')),
      },
      { idempotencyKey: `studio-admin-upstream-${identifier}` },
    );
    gwNote('gateway.upstream_update', result, `upstream ${identifier} updated`);
    if (result.ok) state = applyGatewayUpstream(state, result.data?.upstream);
    paint();
  };

  const upstreamTest = async (id) => {
    if (!caps.canManageGateway) return;
    const result = await client.call('gateway.upstream_test', { identifier: id });
    gwNote('gateway.upstream_test', result, `upstream ${id} probed`);
    if (result.ok) state = applyGatewayUpstreamTest(state, id, result.data?.outcome ?? 'unknown');
    paint();
  };

  const upstreamDelete = async (id) => {
    if (!caps.canManageGateway) return;
    const armed = state.gatewayResources?.upstreamDeleteArmed;
    if (armed && armed.id === id && Date.now() < armed.until) {
      const result = await client.call(
        'gateway.upstream_delete',
        { identifier: id },
        { idempotencyKey: `studio-gw-upstream-delete-${id}-${Date.now()}` },
      );
      gwNote('gateway.upstream_delete', result, `upstream ${id} deleted`);
      if (result.ok) state = applyGatewayUpstreamDelete(state, id);
      state = { ...state, gatewayResources: { ...state.gatewayResources, upstreamDeleteArmed: null } };
      paint();
    } else {
      state = gwArm('upstreamDeleteArmed', id);
      paint();
    }
  };

  const profileUpsert = async (form) => {
    if (!caps.canManageGateway) return;
    const data = new win.FormData(form);
    const identifier = String(data.get('identifier') ?? '').trim();
    const primary = String(data.get('primary_upstream') ?? '').trim();
    if (!identifier || !primary) {
      flash('INVALID_ARGUMENT', 'a profile needs an identifier and a primary upstream');
      return;
    }
    const budget = Number(data.get('token_budget') ?? '');
    const timeout = Number(data.get('timeout_seconds') ?? '');
    const result = await client.call(
      'gateway.profile_upsert',
      {
        identifier,
        capability_tags: gwSplitList(data.get('capability_tags')),
        primary_upstream: primary,
        fallback_chain: gwSplitList(data.get('fallback_chain')),
        token_budget: Number.isFinite(budget) && budget > 0 ? budget : undefined,
        timeout_seconds: Number.isFinite(timeout) && timeout > 0 ? timeout : undefined,
      },
      { idempotencyKey: `studio-gw-profile-${identifier}-${Date.now()}` },
    );
    gwNote('gateway.profile_upsert', result, `profile ${identifier} upserted`);
    if (result.ok) state = applyGatewayProfile(state, result.data?.profile);
    paint();
  };

  const profileDelete = async (id) => {
    if (!caps.canManageGateway) return;
    const armed = state.gatewayResources?.profileDeleteArmed;
    if (armed && armed.id === id && Date.now() < armed.until) {
      const result = await client.call(
        'gateway.profile_delete',
        { identifier: id },
        { idempotencyKey: `studio-gw-profile-delete-${id}-${Date.now()}` },
      );
      gwNote('gateway.profile_delete', result, `profile ${id} deleted`);
      if (result.ok) state = applyGatewayProfileDelete(state, id);
      state = { ...state, gatewayResources: { ...state.gatewayResources, profileDeleteArmed: null } };
      paint();
    } else {
      state = gwArm('profileDeleteArmed', id);
      paint();
    }
  };

  const gwKeyIssue = async (form) => {
    if (!caps.canManageGateway) return;
    const data = new win.FormData(form);
    const label = String(data.get('label') ?? '').trim();
    // The registry requires an idempotency key on this write; without one the
    // gateway answers 400 INVALID_SCHEMA on every attempt (K5 browser test).
    const result = await client.call(
      'gateway.key_issue',
      {
        label: label || undefined,
        capture_enabled: false,
      },
      { idempotencyKey: `studio-gw-key-${Date.now()}-${Math.random().toString(36).slice(2, 10)}` },
    );
    gwNote('gateway.key_issue', result, 'gateway key issued');
    if (result.ok) {
      state = rememberGatewayResourceSecret(state, {
        key_id: result.data?.key_id ?? '',
        secret: result.data?.secret ?? '',
      });
      state = applyGatewayKey(state, result.data);
    }
    paint();
  };

  const gwKeyRevoke = async (id) => {
    if (!caps.canManageGateway) return;
    const armed = state.gatewayResources?.keyRevokeArmed;
    if (armed && armed.id === id && Date.now() < armed.until) {
      const result = await client.call(
        'gateway.key_revoke',
        { key_id: id },
        { idempotencyKey: `studio-gw-key-revoke-${id}-${Date.now()}` },
      );
      gwNote('gateway.key_revoke', result, `gateway key ${id} revoked`);
      if (result.ok) state = applyGatewayKeyRevoke(state, id);
      state = { ...state, gatewayResources: { ...state.gatewayResources, keyRevokeArmed: null } };
      paint();
    } else {
      state = gwArm('keyRevokeArmed', id);
      paint();
    }
  };

  const forgetGwSecret = () => {
    state = forgetGatewayResourceSecret(state);
    paint();
  };

  const armGatewayPurge = () => {
    if (!caps.canPurgeGateway) return;
    state = gwArm('purgeArmed');
    paint();
  };

  const gwPurge = async (form) => {
    if (!caps.canPurgeGateway) {
      flash('FORBIDDEN', 'purging captured data needs gateway:admin');
      return;
    }
    const armed = state.gatewayResources?.purgeArmed;
    if (!armed || Date.now() >= armed.until) {
      flash('PURGE_NOT_ARMED', 'arm the purge first');
      return;
    }
    const data = new win.FormData(form);
    const keyId = String(data.get('key_id') ?? '').trim();
    const confirm = String(data.get('confirm') ?? '');
    if (confirm !== `PURGE ${who.tenantId}`) {
      flash('PURGE_CONFIRM_MISMATCH', `type the full confirmation: PURGE ${who.tenantId}`);
      return;
    }
    if (!keyId) {
      flash('INVALID_ARGUMENT', 'choose a key to purge');
      return;
    }
    const result = await client.call(
      'gateway.data_purge',
      { key_id: keyId },
      { idempotencyKey: `studio-admin-purge-${keyId}-t${Date.now()}` },
    );
    gwNote('gateway.data_purge', result, `purged captured records for ${keyId}`);
    state = { ...state, gatewayResources: { ...state.gatewayResources, purgeArmed: null } };
    paint();
  };

  // A console audit line: every mutation reports its outcome here, so the
  // operator can see what the last button did.
  const note = (op, result, okMessage) => {
    state = {
      ...state,
      lastAction: {
        op,
        message: result.ok ? okMessage : `${result.error?.code ?? 'error'}: ${result.error?.message ?? 'failed'}`,
      },
    };
  };

  // ---- memory-asset console (admin surface) ----
  // The console reports its mutations on its own audit line, not the top-level
  // one, so the operator can tell which console acted last.
  const assetNote = (op, result, okMessage) => {
    state = {
      ...state,
      assets: {
        ...state.assets,
        lastAction: {
          op,
          message:
            result.ok ? okMessage : `${result.error?.code ?? 'error'}: ${result.error?.message ?? 'failed'}`,
        },
      },
    };
  };

  // The documents / skills consoles report their mutations on their own
  // audit lines, so an operator can tell which console acted last.
  const consoleNote = (field, op, result, okMessage) => {
    state = {
      ...state,
      assets: {
        ...state.assets,
        [field]: {
          op,
          message: result.ok
            ? okMessage
            : `${result.error?.code ?? 'error'}: ${result.error?.message ?? 'failed'}`,
        },
      },
    };
  };
  const docNote = (op, result, okMessage) => consoleNote('docLastAction', op, result, okMessage);
  const skillNote = (op, result, okMessage) =>
    consoleNote('skillLastAction', op, result, okMessage);

  // An `ETAG_MISMATCH` on any asset mutation moves the studio to the conflict
  // UI: the conflict alert lives on the editor page (multi-page layout), so
  // the view switches there and the operator reloads or discards.
  // (Documents / skills mutations send no `expected_etag` — the registry
  // marks them `Concurrency::NotApplicable` — so this path is memory-only.)
  const assetConflict = (result) => {
    if (!result.ok && result.error?.code === 'ETAG_MISMATCH') {
      state = {
        ...state,
        phase: 'conflict',
        conflict: {
          code: 'ETAG_MISMATCH',
          message:
            'This memory changed since you opened it. Reload to see the new revision, or discard it.',
        },
        error: null,
        view: 'editor',
      };
      paint();
      return true;
    }
    return false;
  };

  // The memory-asset list reuses the tree store; the boot already loads the
  // first page, so the console adds no boot request. A filter or "load more"
  // re-issues `memory.list` with the kind filter (empty = all kinds).
  const loadMemoryList = async (cursor, kinds) => {
    if (!caps.canBrowse) return;
    const result = await client.call(
      'memory.list',
      memoryListInput(cursor, kinds ?? state.assets.kindFilter, state.tenantWide),
    );
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    const items = Array.isArray(result.data?.items) ? result.data.items : [];
    state = cursor
      ? {
          ...state,
          treeItems: [...(state.treeItems ?? []), ...items],
          treeCursor: result.data?.next_cursor ?? null,
          treeTotal: Number(result.data?.total ?? 0),
        }
      : applyMemoryList(state, result.data ?? {});
    paint();
  };

  const filterMemoryKinds = async (form) => {
    if (!caps.canBrowse) return;
    const kind = String(form.querySelector('[name="kind"]')?.value ?? '');
    state = {
      ...state,
      assets: { ...state.assets, kindFilter: kind ? [kind] : [] },
    };
    await loadMemoryList(null, state.assets.kindFilter);
  };

  const storeEpisode = async (form) => {
    if (!canUseMemoryForms(state.scopes)) {
      flash('FORBIDDEN', 'storing episodes needs memory:write');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      // The stable boot session (fix for "write hardcodes a throwaway
      // session the read never uses"): when the field is left blank, the
      // episode is stored under the same `session_id`/`agent_id` the read
      // context carries, so the studio can read its own memory back.
      sessionId: String(data.get('session_id') ?? '').trim() || config.studioSessionId,
      agentId: config.agentId,
      episodeType: String(data.get('episode_type') ?? '').trim(),
      summary: String(data.get('summary') ?? '').trim(),
      outcome: String(data.get('outcome') ?? '').trim(),
    };
    const invalid = validateMemoryEpisode(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = memoryEpisodeInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('memory.store_episode', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    const conflicted = !result.ok && assetConflict(result);
    if (result.ok) {
      state = { ...state, phase: 'idle' };
    } else if (!conflicted) {
      flash(result.error.code, result.error.message);
    }
    assetNote('memory.store_episode', result, 'episode stored');
    if (!conflicted) await loadMemoryList(null, state.assets.kindFilter);
  };

  const proposeFact = async (form) => {
    if (!canUseMemoryForms(state.scopes)) {
      flash('FORBIDDEN', 'proposing facts needs memory:write');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      subjectId: String(data.get('subject_id') ?? '').trim(),
      predicate: String(data.get('predicate') ?? '').trim(),
      object: String(data.get('object') ?? '').trim(),
      confidence: String(data.get('confidence') ?? '').trim(),
    };
    const invalid = validateMemoryFact(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = memoryFactInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('memory.propose_fact', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    const conflicted = !result.ok && assetConflict(result);
    if (result.ok) {
      state = { ...state, phase: 'idle' };
    } else if (!conflicted) {
      flash(result.error.code, result.error.message);
    }
    assetNote('memory.propose_fact', result, 'fact proposed for review');
    if (!conflicted) paint();
  };

  const setValidity = async (form) => {
    if (!canReviewMemory(state.scopes)) {
      flash('FORBIDDEN', 'setting validity needs memory:review');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      id: String(data.get('id') ?? '').trim(),
      applicable: String(data.get('applicable') ?? '') === 'true',
      reason: String(data.get('reason') ?? '').trim(),
    };
    const invalid = validateMemoryValidity(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    if (!memoryEtag(state.selected)) {
      flash('INVALID_ARGUMENT', 'select the record you are modifying first');
      return;
    }
    const prepared = memoryValidityInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('memory.validity_set', prepared.input, {
      expectedEtag: memoryEtag(state.selected),
      idempotencyKey: prepared.idempotencyKey,
    });
    const conflicted = !result.ok && assetConflict(result);
    if (result.ok) {
      state = { ...state, phase: 'idle' };
    } else if (!conflicted) {
      flash(result.error.code, result.error.message);
    }
    assetNote('memory.validity_set', result, 'validity set');
    if (!conflicted) paint();
  };

  const linkCode = async (form) => {
    if (!canUseMemoryForms(state.scopes)) {
      flash('FORBIDDEN', 'linking to code needs memory:write');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      memoryRef: String(data.get('memory_ref') ?? '').trim(),
      codeRef: String(data.get('code_ref') ?? '').trim(),
      kind: String(data.get('kind') ?? '').trim(),
      confidence: String(data.get('confidence') ?? '').trim(),
    };
    const invalid = validateMemoryCodeLink(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = memoryCodeLinkInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('memory.code_link', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    const conflicted = !result.ok && assetConflict(result);
    if (result.ok) {
      state = { ...state, phase: 'idle' };
    } else if (!conflicted) {
      flash(result.error.code, result.error.message);
    }
    assetNote('memory.code_link', result, 'code link recorded');
    if (!conflicted) paint();
  };

  const unlinkCode = async (form) => {
    // code_unlink is a memory:forget operation in the registry.
    if (!canForgetMemory(state.scopes)) {
      flash('FORBIDDEN', 'unlinking from code needs memory:forget');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      linkId: String(data.get('link_id') ?? '').trim(),
      reason: String(data.get('reason') ?? '').trim(),
    };
    const invalid = validateMemoryCodeUnlink(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    if (!memoryEtag(state.selected)) {
      flash('INVALID_ARGUMENT', 'select the linked record first (its etag is the precondition)');
      return;
    }
    const prepared = memoryCodeUnlinkInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('memory.code_unlink', prepared.input, {
      expectedEtag: memoryEtag(state.selected),
      idempotencyKey: prepared.idempotencyKey,
    });
    const conflicted = !result.ok && assetConflict(result);
    if (result.ok) {
      state = { ...state, phase: 'idle' };
    } else if (!conflicted) {
      flash(result.error.code, result.error.message);
    }
    assetNote('memory.code_unlink', result, 'code link removed');
    if (!conflicted) paint();
  };

  // The two-step armed confirm: the first submit arms (30s), the second one
  // within the window sends; an un-armed click sends nothing.
  let forgetArmTimer = null;
  const armForget = () => {
    if (forgetArmTimer) {
      win.clearTimeout(forgetArmTimer);
      forgetArmTimer = null;
    }
    const id = state.selectedId;
    if (!id) {
      flash('INVALID_ARGUMENT', 'select a record first');
      return;
    }
    state = {
      ...state,
      assets: { ...state.assets, forgetArmed: { id, until: Date.now() + 30000 } },
    };
    paint();
    forgetArmTimer = win.setTimeout(() => {
      forgetArmTimer = null;
      state = { ...state, assets: { ...state.assets, forgetArmed: null } };
      paint();
    }, 30000);
  };

  const forgetRecord = async (form) => {
    if (!canForgetMemory(state.scopes)) {
      flash('FORBIDDEN', 'forgetting needs memory:forget');
      return;
    }
    const data = new win.FormData(form);
    const id = String(data.get('id') ?? '').trim();
    if (!id) {
      flash('INVALID_ARGUMENT', 'a record id is required');
      return;
    }
    if (!memoryEtag(state.selected)) {
      flash('INVALID_ARGUMENT', 'select the record to forget first');
      return;
    }
    const armed = state.assets.forgetArmed;
    if (!armed || armed.id !== id) {
      armForget();
      return;
    }
    if (forgetArmTimer) {
      win.clearTimeout(forgetArmTimer);
      forgetArmTimer = null;
    }
    const fields = { id, reason: String(data.get('reason') ?? '').trim() };
    const record = {
      id: state.selected.reference.id ?? id,
      kind: state.selected.reference.kind,
      etag: memoryEtag(state.selected),
    };
    const prepared = memoryForgetInput(fields, record);
    state = {
      ...state,
      assets: { ...state.assets, forgetArmed: null },
      phase: 'saving',
    };
    paint();
    const result = await client.call('memory.forget', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    const conflicted = !result.ok && assetConflict(result);
    if (result.ok) {
      state = { ...state, phase: 'idle', selected: null, selectedId: null };
    } else if (!conflicted) {
      flash(result.error.code, result.error.message);
    }
    assetNote('memory.forget', result, 'record forgotten (a tombstone remains)');
    if (!conflicted) {
      await loadMemoryList(null, state.assets.kindFilter);
    }
  };

  // ---- sessions console (admin surface) ----
  // Appending and committing need `memory:write`; deleting is a separate
  // scope (`memory:session_manage`) — a principal with write but without
  // session_manage gets append/commit and no delete control (I-4).
  // Deletion is a tombstone in the deletion ledger, confirmed with the
  // same two-step typed-id pattern as a source removal.
  const sessionNote = (op, result, okMessage) =>
    consoleNote('sessionLastAction', op, result, okMessage);

  const sessionAppend = async (form) => {
    if (!caps.canManageSessions) {
      flash('FORBIDDEN', 'appending to a session needs memory:write');
      return;
    }
    if (!state.selectedSession) {
      flash('INVALID_ARGUMENT', 'select a session to append a turn');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      sessionId: state.selectedSession.session_id,
      role: String(data.get('role') ?? '').trim(),
      content: String(data.get('content') ?? '').trim(),
    };
    const invalid = validateSessionAppend(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = sessionAppendInput(fields);
    const result = await client.call('memory.session_append', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = applyTurnReceipt(state, result.data ?? {});
    } else {
      flash(result.error.code, result.error.message);
    }
    sessionNote(
      'memory.session_append',
      result,
      (result.data ?? {}).appended === false ? 'turn already present (idempotent retry)' : 'turn appended',
    );
    paint();
  };

  const sessionCommit = async (form) => {
    if (!caps.canManageSessions) {
      flash('FORBIDDEN', 'committing a session needs memory:write');
      return;
    }
    if (!state.selectedSession) {
      flash('INVALID_ARGUMENT', 'select a session to commit');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      sessionId: state.selectedSession.session_id,
      retainRecentTurns: String(data.get('retainRecentTurns') ?? ''),
      extract: data.get('extract') === 'on',
    };
    const invalid = validateSessionCommit(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = sessionCommitInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('memory.session_commit', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = applySessionCommit(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    sessionNote(
      'memory.session_commit',
      result,
      'session committed (archived turns survive as an artifact)',
    );
    paint();
  };

  let sessionDeleteArmTimer = null;
  const sessionDelete = async (form) => {
    if (!caps.canDeleteSessions) {
      flash('FORBIDDEN', 'deleting a session needs memory:session_manage');
      return;
    }
    if (!state.selectedSession) {
      flash('INVALID_ARGUMENT', 'select a session to delete');
      return;
    }
    const data = new win.FormData(form);
    const id = state.selectedSession.session_id;
    const invalid = validateSessionDelete({
      sessionId: id,
      reason: String(data.get('reason') ?? '').trim(),
    });
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const armed = state.assets.sessionDeleteArmed;
    if (!armed || armed.id !== id) {
      if (sessionDeleteArmTimer) {
        win.clearTimeout(sessionDeleteArmTimer);
        sessionDeleteArmTimer = null;
      }
      state = {
        ...state,
        assets: { ...state.assets, sessionDeleteArmed: { id, until: Date.now() + 30000 } },
      };
      paint();
      sessionDeleteArmTimer = win.setTimeout(() => {
        sessionDeleteArmTimer = null;
        state = { ...state, assets: { ...state.assets, sessionDeleteArmed: null } };
        paint();
      }, 30000);
      return;
    }
    if (!typedIdConfirm(String(data.get('confirmId') ?? ''), id)) {
      flash('INVALID_ARGUMENT', 'type the session id to confirm the deletion');
      return;
    }
    if (sessionDeleteArmTimer) {
      win.clearTimeout(sessionDeleteArmTimer);
      sessionDeleteArmTimer = null;
    }
    const prepared = sessionDeleteInput({ sessionId: id, reason: String(data.get('reason') ?? '').trim() });
    state = {
      ...state,
      assets: { ...state.assets, sessionDeleteArmed: null },
      phase: 'saving',
    };
    paint();
    const result = await client.call('memory.session_delete', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = applySessionDeletion(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    sessionNote('memory.session_delete', result, 'session tombstoned (a ledger entry remains)');
    if (result.ok) await loadSessions();
  };

  // ---- working blocks console (admin surface) ----
  // Putting and removing need `memory:write` (+ `memory:read`); planning an
  // eviction is a separate manage-level probe. Working memory is protected by
  // the Context Budget (spec §23), so a removal should follow an eviction
  // plan; the note is rendered with the console (I-4 honesty).
  const workingNote = (op, result, okMessage) =>
    consoleNote('workingLastAction', op, result, okMessage);

  const loadWorkingBlocks = async (sessionId, agentId, cursor = null) => {
    if (!caps.canBrowse) return;
    const prepared = workingListInput(cursor, 50, { sessionId, agentId });
    const result = await client.call('memory.list_working_blocks', prepared);
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = cursor
      ? {
          ...state,
          assets: {
            ...state.assets,
            workingBlocks: {
              ...state.assets.workingBlocks,
              items: [...state.assets.workingBlocks.items, ...(result.data?.items ?? [])],
              cursor: result.data?.next_cursor ?? null,
            },
          },
        }
      : applyWorkingList(state, result.data ?? {});
    paint();
  };

  const workingPut = async (form) => {
    if (!caps.canManageWorking) {
      flash('FORBIDDEN', 'writing a working block needs memory:write');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      sessionId: String(data.get('sessionId') ?? '').trim(),
      agentId: String(data.get('agentId') ?? '').trim(),
      blockType: String(data.get('blockType') ?? '').trim(),
      content: String(data.get('content') ?? '').trim(),
      language: String(data.get('language') ?? '').trim(),
      priority: String(data.get('priority') ?? '').trim(),
      protected: data.get('protected') === 'on',
      ttl: String(data.get('ttl') ?? '').trim(),
    };
    const invalid = validateWorkingPut(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = workingPutInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    // The gateway gate for Concurrency::ExpectedEtag requires a present
    // `expected_etag`; a new block has no prior revision, so a non-blank
    // placeholder satisfies the precondition (the domain service does not
    // CAS it, matching the bot client's `"auto-etag"` pattern).
    const result = await client.call('memory.put_working_block', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
      expectedEtag: '"new"',
    });
    if (result.ok) {
      state = applyWorkingPut(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    workingNote('memory.put_working_block', result, 'working block written (budget-checked)');
    paint();
  };

  let workingRemoveArmTimer = null;
  const workingRemove = async (form) => {
    if (!caps.canManageWorking) {
      flash('FORBIDDEN', 'removing a working block needs memory:write');
      return;
    }
    if (!state.selectedWorkingBlock) {
      flash('INVALID_ARGUMENT', 'select a working block to remove');
      return;
    }
    const block = state.selectedWorkingBlock;
    const id = block.reference?.id ?? block.id;
    const revision = block.reference?.revision ?? block.reference?.etag ?? block.revision ?? '';
    const data = new win.FormData(form);
    const invalid = validateWorkingRemove({ blockId: id });
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const armed = state.assets.workingRemoveArmed;
    if (!armed || armed.id !== id) {
      if (workingRemoveArmTimer) {
        win.clearTimeout(workingRemoveArmTimer);
        workingRemoveArmTimer = null;
      }
      state = {
        ...state,
        assets: { ...state.assets, workingRemoveArmed: { id, until: Date.now() + 30000 } },
      };
      paint();
      workingRemoveArmTimer = win.setTimeout(() => {
        workingRemoveArmTimer = null;
        state = { ...state, assets: { ...state.assets, workingRemoveArmed: null } };
        paint();
      }, 30000);
      return;
    }
    if (!typedIdConfirm(String(data.get('confirmId') ?? ''), id)) {
      flash('INVALID_ARGUMENT', 'type the block id to confirm the removal');
      return;
    }
    if (workingRemoveArmTimer) {
      win.clearTimeout(workingRemoveArmTimer);
      workingRemoveArmTimer = null;
    }
    const prepared = workingRemoveInput({ blockId: id }, { id, revision });
    state = {
      ...state,
      assets: { ...state.assets, workingRemoveArmed: null },
      phase: 'saving',
    };
    paint();
    const result = await client.call('memory.remove_working_block', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = applyWorkingRemove(state, result.data ?? {});
      state = { ...state, phase: 'idle', selectedWorkingBlock: null, selectedWorkingBlockId: null };
    } else {
      flash(result.error.code, result.error.message);
    }
    workingNote('memory.remove_working_block', result, 'working block removed');
    paint();
  };

  const workingEvict = async (form) => {
    if (!caps.canEvaluateEviction) {
      flash('FORBIDDEN', 'planning an eviction needs memory:manage');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      sessionId: String(data.get('sessionId') ?? '').trim(),
      agentId: String(data.get('agentId') ?? '').trim(),
      requiredTokens: String(data.get('requiredTokens') ?? '').trim(),
      dryRun: data.get('dryRun') !== 'off',
    };
    const invalid = validateEviction(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = evaluateEvictionInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('memory.evaluate_eviction', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = applyEvictionPlan(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    workingNote(
      'memory.evaluate_eviction',
      result,
      'eviction planned (candidates listed; nothing applied in a dry run)',
    );
    paint();
  };

  // ---- privacy console (admin surface) ----
  // Reading an entry or scanning text needs `memory:read`; upserting a value
  // or toggling masking needs `memory:write` alone (per the service). The
  // registry has no bulk list and no delete — the console never renders a
  // delete control (I-4 honesty).
  const privacyNote = (op, result, okMessage) =>
    consoleNote('privacyLastAction', op, result, okMessage);

  const privacyGet = async (form) => {
    if (!caps.canReadPrivacy) {
      flash('FORBIDDEN', 'reading a privacy entry needs memory:read');
      return;
    }
    const data = new win.FormData(form);
    const key = String(data.get('key') ?? '').trim();
    const invalid = validatePrivacyGet({ key });
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const raw = data.get('raw') === 'on';
    const input = privacyGetInput(key, raw);
    const result = await client.call('memory.privacy_get', input);
    if (result.ok) {
      state = applyPrivacyGet(state, result.data ?? {});
    } else {
      flash(result.error.code, result.error.message);
    }
    privacyNote('memory.privacy_get', result, 'entry read (raw value only when requested)');
    paint();
  };

  const privacyScan = async (form) => {
    if (!caps.canReadPrivacy) {
      flash('FORBIDDEN', 'scanning text needs memory:read');
      return;
    }
    const data = new win.FormData(form);
    const text = String(data.get('text') ?? '').trim();
    const invalid = validatePrivacyScan({ text });
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const input = privacyScanInput(text);
    const result = await client.call('memory.privacy_scan', input);
    if (result.ok) {
      state = applyPrivacyScan(state, result.data ?? {});
    } else {
      flash(result.error.code, result.error.message);
    }
    privacyNote('memory.privacy_scan', result, 'scan complete (offsets reported, never the values)');
    paint();
  };

  const privacyUpsert = async (form) => {
    if (!caps.canWritePrivacy) {
      flash('FORBIDDEN', 'cataloguing a value needs memory:write');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      category: String(data.get('category') ?? '').trim(),
      field: String(data.get('field') ?? '').trim(),
      value: String(data.get('value') ?? '').trim(),
    };
    const invalid = validatePrivacyUpsert(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = privacyUpsertInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('memory.privacy_upsert', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = applyPrivacyUpsert(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    privacyNote('memory.privacy_upsert', result, 'value catalogued (placeholder returned)');
    paint();
  };

  const privacyActivate = async (form) => {
    if (!caps.canWritePrivacy) {
      flash('FORBIDDEN', 'toggling masking needs memory:write');
      return;
    }
    const data = new win.FormData(form);
    const enabled = data.get('enabled') === 'on';
    const prepared = privacyActivateInput(enabled);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('memory.privacy_activate', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = applyPrivacyActivate(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    privacyNote('memory.privacy_activate', result, 'masking toggled');
    paint();
  };

  // ---- rules & recall policy console (admin surface) ----
  // Searching compiled rules needs `memory:read`; compiling a rule or setting
  // the recall policy needs `memory:manage` alone (per the service — a
  // manage-only principal may do both without read). The registry has no
  // bulk list and no delete — the console never renders a delete control
  // (I-4 honesty).
  const ruleNote = (op, result, okMessage) =>
    consoleNote('ruleLastAction', op, result, okMessage);

  const ruleSearch = async (form) => {
    if (!caps.canSearchRules) {
      flash('FORBIDDEN', 'searching compiled rules needs memory:read');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      kind: String(data.get('kind') ?? '').trim(),
      language: String(data.get('language') ?? '').trim(),
      summary: String(data.get('summary') ?? '').trim(),
      content: String(data.get('content') ?? '').trim(),
      id: String(data.get('id') ?? '').trim(),
      trust: String(data.get('trust') ?? '').trim(),
      text: String(data.get('text') ?? '').trim(),
      max_results: data.get('max_results'),
      threshold: data.get('threshold'),
    };
    const invalid = validateRuleSearch(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const input = ruleSearchInput(fields);
    const result = await client.call('memory.rule_search', input);
    if (result.ok) {
      state = applyRuleSearch(state, result.data ?? {});
    } else {
      flash(result.error.code, result.error.message);
    }
    ruleNote('memory.rule_search', result, 'search complete (hits carry provenance)');
    paint();
  };

  const ruleCompile = async (form) => {
    if (!caps.canManageRules) {
      flash('FORBIDDEN', 'compiling a rule needs memory:manage');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      name: String(data.get('name') ?? '').trim(),
      expression: String(data.get('expression') ?? '').trim(),
      action: String(data.get('action') ?? '').trim(),
      skill_ref: String(data.get('skill_ref') ?? '').trim(),
    };
    const invalid = validateRuleCompile(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = ruleCompileInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('memory.rule_compile', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = applyRuleCompile(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    ruleNote('memory.rule_compile', result, 'rule compiled (RuleView returned)');
    paint();
  };

  const recallPolicySet = async (form) => {
    if (!caps.canManageRules) {
      flash('FORBIDDEN', 'setting the recall policy needs memory:manage');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      mode: String(data.get('mode') ?? '').trim(),
      fallback_allowed: data.get('fallback_allowed') === 'on',
      etag: String(data.get('etag') ?? '').trim(),
    };
    const invalid = validateRecallPolicySet(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = recallPolicySetInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    // The etag rides in the request context (the wire input struct has no
    // etag field). The registry declares this op `concurrency: not_applicable`
    // — the service applies the etag as an optional lost-update guard — so the
    // field is sent only when the operator observed one.
    const extra = { idempotencyKey: prepared.idempotencyKey };
    if (fields.etag) extra.expectedEtag = fields.etag;
    const result = await client.call('memory.recall_policy_set', prepared.input, extra);
    if (result.ok) {
      state = applyRecallPolicySet(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    ruleNote('memory.recall_policy_set', result, 'recall policy set');
    paint();
  };

  // ---- procedures console (write-only; I-4: no list, no delete) ----
  // The candidate's lifecycle state is observed from these responses. register
  // + outcome need memory:procedure_write alone; review needs
  // memory:procedure_review alone. review + outcome are RevisionCas (etag).
  const procedureNote = (op, result, okMessage) =>
    consoleNote('procedureLastAction', op, result, okMessage);

  const procedureRegister = async (form) => {
    if (!caps.canManageProcedures) {
      flash('FORBIDDEN', 'registering a candidate needs memory:procedure_write');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      name: String(data.get('name') ?? '').trim(),
      language: String(data.get('language') ?? '').trim(),
      steps: String(data.get('steps') ?? ''),
      preconditions: String(data.get('preconditions') ?? ''),
      permissions: String(data.get('permissions') ?? '').trim(),
      evidence_id: String(data.get('evidence_id') ?? '').trim(),
      evidence_source_ref: String(data.get('evidence_source_ref') ?? '').trim(),
      evidence_confidence: data.get('evidence_confidence'),
      evidence_source_group: String(data.get('evidence_source_group') ?? '').trim(),
      source_episodes: String(data.get('source_episodes') ?? '').trim(),
    };
    const invalid = validateProcedureRegister(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = procedureRegisterInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('memory.register_procedure_candidate', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = applyProcedureRegister(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    procedureNote('memory.register_procedure_candidate', result, 'candidate registered (ProcedureView returned)');
    paint();
  };

  const procedureReview = async (form) => {
    if (!caps.canReviewProcedures) {
      flash('FORBIDDEN', 'reviewing a candidate needs memory:procedure_review');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      procedureId: String(data.get('procedure_id') ?? '').trim(),
      decision: String(data.get('decision') ?? '').trim(),
      evidence_ids: String(data.get('evidence_ids') ?? '').trim(),
      etag: String(data.get('etag') ?? '').trim(),
    };
    const invalid = validateProcedureReview(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = procedureReviewInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('memory.review_procedure', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = applyProcedureReview(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    procedureNote('memory.review_procedure', result, 'candidate reviewed (ProcedureView returned)');
    paint();
  };

  const procedureOutcome = async (form) => {
    if (!caps.canManageProcedures) {
      flash('FORBIDDEN', 'recording a run needs memory:procedure_write');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      procedureId: String(data.get('procedure_id') ?? '').trim(),
      success: data.get('success') === 'on',
      etag: String(data.get('etag') ?? '').trim(),
    };
    const invalid = validateProcedureOutcome(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = procedureOutcomeInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('memory.record_procedure_outcome', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = applyProcedureOutcome(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    procedureNote('memory.record_procedure_outcome', result, 'run recorded (ChangeReceipt returned)');
    paint();
  };

  // ---- consolidation console (admin surface, design §5.9) ----
  // The console never polls a consolidation job: the operator clicks the
  // "check again" button (an explicit read). A reconsolidation window is an
  // optimistic-concurrency write (RevisionCas): begin opens it (precondition:
  // no window already open), commit applies a patch inside it (precondition:
  // a window is open). Verification / Promotion Gates are server-side.
  const consolidationNote = (op, result, okMessage) =>
    consoleNote('consolidationLastAction', op, result, okMessage);

  const consolidate = async (form) => {
    if (!caps.canTriggerConsolidation) {
      flash('FORBIDDEN', 'triggering a consolidation needs memory:consolidate');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      episode_ids: String(data.get('episode_ids') ?? ''),
      policy_id: String(data.get('policy_id') ?? '').trim(),
    };
    const invalid = validateConsolidate(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = consolidateInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('memory.consolidate', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = applyConsolidationTrigger(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    consolidationNote('memory.consolidate', result, 'job submitted (JobHandle returned)');
    paint();
  };

  const getConsolidationJob = async (form) => {
    if (!caps.canReadConsolidation) {
      flash('FORBIDDEN', 'checking a consolidation job needs memory:read');
      return;
    }
    const data = new win.FormData(form);
    const fields = { job_id: String(data.get('job_id') ?? '').trim() };
    const invalid = validateGetConsolidationJob(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = getConsolidationJobInput(fields);
    const result = await client.call(
      'memory.get_consolidation_job',
      prepared.input,
    );
    if (result.ok) {
      state = applyConsolidationJob(state, result.data ?? {});
    } else {
      flash(result.error.code, result.error.message);
    }
    consolidationNote(
      'memory.get_consolidation_job',
      result,
      'job checked (JobView returned)',
    );
    paint();
  };

  const getBudget = async (form) => {
    if (!caps.canReadConsolidation) {
      flash('FORBIDDEN', 'reading the budget needs memory:read');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      agent_id: String(data.get('agent_id') ?? '').trim(),
      session_id: String(data.get('session_id') ?? '').trim(),
    };
    const invalid = validateGetBudget(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = getBudgetInput(fields);
    const result = await client.call('memory.get_budget', prepared.input);
    if (result.ok) {
      state = applyBudget(state, result.data ?? {});
    } else {
      flash(result.error.code, result.error.message);
    }
    consolidationNote('memory.get_budget', result, 'budget read (BudgetView returned)');
    paint();
  };

  const beginReconsolidation = async (form) => {
    if (!caps.canReconsolidate) {
      flash('FORBIDDEN', 'opening a reconsolidation window needs memory:write');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      fact_id: String(data.get('fact_id') ?? '').trim(),
      etag: String(data.get('etag') ?? '').trim(),
      window_hours: String(data.get('window_hours') ?? '').trim(),
    };
    const invalid = validateBeginReconsolidation(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = beginReconsolidationInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call(
      'memory.begin_reconsolidation',
      prepared.input,
      { idempotencyKey: prepared.idempotencyKey },
    );
    if (result.ok) {
      state = applyReconsolidationWindow(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    consolidationNote(
      'memory.begin_reconsolidation',
      result,
      'window opened (ReconsolidationWindow returned)',
    );
    paint();
  };

  const commitReconsolidation = async (form) => {
    if (!caps.canReconsolidate) {
      flash('FORBIDDEN', 'committing a reconsolidation needs memory:write');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      window_id: String(data.get('window_id') ?? '').trim(),
      etag: String(data.get('etag') ?? '').trim(),
      summary: String(data.get('summary') ?? '').trim(),
      content: String(data.get('content') ?? '').trim(),
    };
    const invalid = validateCommitReconsolidation(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = commitReconsolidationInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call(
      'memory.commit_reconsolidation',
      prepared.input,
      { idempotencyKey: prepared.idempotencyKey },
    );
    if (result.ok) {
      state = applyReconsolidationReceipt(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    consolidationNote(
      'memory.commit_reconsolidation',
      result,
      'window committed (ChangeReceipt returned)',
    );
    paint();
  };

  // ---- requirements console (admin surface, design §5.11) ----
  // `list` and `extract` are reads (they read the index and filter candidates);
  // `review` is an optimistic-concurrency write (RevisionCas): it must hold the
  // candidate's `expected_etag` (else EtagMismatch) and the candidate must be in
  // `candidate` status (else RequirementStateConflict).
  const requirementsNote = (op, result, okMessage) =>
    consoleNote('requirementsLastAction', op, result, okMessage);
  const splitCsv = (raw) =>
    String(raw)
      .split(',')
      .map((entry) => entry.trim())
      .filter(Boolean);

  const requirementsList = async (form) => {
    if (!caps.canListRequirements) {
      flash('FORBIDDEN', 'listing requirements needs document:read');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      document_id: String(data.get('document_id') ?? '').trim(),
      statuses: String(data.get('statuses') ?? ''),
      cursor: String(data.get('cursor') ?? '').trim(),
    };
    const invalid = validateRequirementsList(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const statuses = splitCsv(fields.statuses);
    const input = requirementsListInput(
      fields.cursor || null,
      fields.document_id,
      statuses,
    );
    const result = await client.call('document.list_requirements', input);
    if (result.ok) {
      state = applyRequirementsList(state, result.data ?? {});
    } else {
      flash(result.error.code, result.error.message);
    }
    requirementsNote('document.list_requirements', result, 'requirements listed (Page returned)');
    paint();
  };

  const requirementsExtract = async (form) => {
    if (!caps.canExtractRequirements) {
      flash('FORBIDDEN', 'extracting requirements needs document:analyze');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      document_id: String(data.get('document_id') ?? '').trim(),
      section_refs: String(data.get('section_refs') ?? ''),
      extractor_profile: String(data.get('extractor_profile') ?? '').trim(),
    };
    const invalid = validateRequirementsExtract(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const input = requirementsExtractInput(
      fields.document_id,
      splitCsv(fields.section_refs),
      fields.extractor_profile,
    );
    const result = await client.call('document.extract_requirements', input);
    if (result.ok) {
      state = applyRequirementsList(state, result.data ?? {});
    } else {
      flash(result.error.code, result.error.message);
    }
    requirementsNote('document.extract_requirements', result, 'candidates extracted (Page returned)');
    paint();
  };

  const requirementReview = async (form) => {
    if (!caps.canReviewRequirements) {
      flash('FORBIDDEN', 'reviewing a requirement needs document:review');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      candidate_id: String(data.get('candidate_id') ?? '').trim(),
      decision: String(data.get('decision') ?? '').trim(),
      rationale: String(data.get('rationale') ?? ''),
      evidence_ids: String(data.get('evidence_ids') ?? ''),
      etag: String(data.get('etag') ?? '').trim(),
    };
    const invalid = validateRequirementReview(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = requirementReviewInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call(
      'document.review_requirement',
      prepared.input,
      { idempotencyKey: prepared.idempotencyKey },
    );
    const conflicted = !result.ok && assetConflict(result);
    if (result.ok) {
      state = applyRequirementReview(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else if (!conflicted) {
      flash(result.error.code, result.error.message);
    }
    requirementsNote('document.review_requirement', result, 'requirement reviewed (reviewed + ChangeReceipt)');
    paint();
  };

  // ---- templates console (admin surface, design §5.14) ----
  // All four ops share the `system:key_admin` scope (section-level). list/get
  // are reads; publish/delete are idempotent writes (one `kind` at a time).
  const templatesNote = (op, result, okMessage) =>
    consoleNote('templatesLastAction', op, result, okMessage);

  const templateList = async (form) => {
    if (!caps.canManageTemplates) {
      flash('FORBIDDEN', 'listing templates needs system:key_admin');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      account_id: String(data.get('account_id') ?? '').trim(),
    };
    const invalid = validateTemplateList(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const input = templateListInput(fields.account_id);
    const result = await client.call('system.template_list', input);
    if (result.ok) {
      state = applyTemplateList(state, result.data ?? {});
    } else {
      flash(result.error.code, result.error.message);
    }
    templatesNote('system.template_list', result, 'templates listed (per kind)');
    paint();
  };

  const templateGet = async (form) => {
    if (!caps.canManageTemplates) {
      flash('FORBIDDEN', 'reading a template needs system:key_admin');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      account_id: String(data.get('account_id') ?? '').trim(),
      kind: String(data.get('kind') ?? '').trim(),
    };
    const invalid = validateTemplateGet(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const input = templateGetInput(fields.account_id, fields.kind);
    const result = await client.call('system.template_get', input);
    if (result.ok) {
      state = applyTemplateGet(state, result.data ?? {});
    } else {
      flash(result.error.code, result.error.message);
    }
    templatesNote('system.template_get', result, 'template read (kind detail)');
    paint();
  };

  const templatePublish = async (form) => {
    if (!caps.canManageTemplates) {
      flash('FORBIDDEN', 'publishing a template needs system:key_admin');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      account_id: String(data.get('account_id') ?? '').trim(),
      kind: String(data.get('kind') ?? '').trim(),
      default_trust: String(data.get('default_trust') ?? '').trim(),
      ttl_hours: String(data.get('ttl_hours') ?? '').trim(),
      consolidate: String(data.get('consolidate') ?? ''),
    };
    const invalid = validateTemplatePublish(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = templatePublishInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call(
      'system.template_publish',
      prepared.input,
      { idempotencyKey: prepared.idempotencyKey },
    );
    const conflicted = !result.ok && assetConflict(result);
    if (result.ok) {
      state = applyTemplateMutation(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else if (!conflicted) {
      flash(result.error.code, result.error.message);
    }
    templatesNote('system.template_publish', result, 'template published (account override)');
    paint();
  };

  const templateDelete = async (form) => {
    if (!caps.canManageTemplates) {
      flash('FORBIDDEN', 'deleting a template needs system:key_admin');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      account_id: String(data.get('account_id') ?? '').trim(),
      kind: String(data.get('kind') ?? '').trim(),
    };
    const invalid = validateTemplateDelete(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = templateDeleteInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call(
      'system.template_delete',
      prepared.input,
      { idempotencyKey: prepared.idempotencyKey },
    );
    const conflicted = !result.ok && assetConflict(result);
    if (result.ok) {
      state = applyTemplateMutation(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else if (!conflicted) {
      flash(result.error.code, result.error.message);
    }
    templatesNote('system.template_delete', result, 'template deleted (restored to default)');
    paint();
  };

  // ---- snapshots console (admin surface, system:snapshot, section gate) ----
  const snapshotsNote = (op, result, okMessage) =>
    consoleNote('snapshotsLastAction', op, result, okMessage);

  let snapshotRestoreArmTimer = null;

  const snapshotLog = async (form) => {
    if (!caps.canManageSnapshots) {
      flash('FORBIDDEN', 'listing snapshots needs system:snapshot');
      return;
    }
    const data = new win.FormData(form);
    const fields = { limit: String(data.get('limit') ?? '').trim() };
    const invalid = validateSnapshotLog(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const input = snapshotLogInput(fields);
    const result = await client.call('system.snapshot_log', input);
    if (result.ok) {
      state = applySnapshotLog(state, result.data ?? {});
    } else {
      flash(result.error.code, result.error.message);
    }
    snapshotsNote('system.snapshot_log', result, 'snapshot chain listed');
    paint();
  };

  const snapshotVersions = async (form) => {
    if (!caps.canManageSnapshots) {
      flash('FORBIDDEN', 'reading snapshot versions needs system:snapshot');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      uri: String(data.get('uri') ?? '').trim(),
      limit: String(data.get('limit') ?? '').trim(),
    };
    const invalid = validateSnapshotVersions(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const input = snapshotVersionsInput(fields);
    const result = await client.call('system.snapshot_versions', input);
    if (result.ok) {
      state = applySnapshotVersions(state, result.data ?? {}, fields.uri);
    } else {
      flash(result.error.code, result.error.message);
    }
    snapshotsNote('system.snapshot_versions', result, 'per-uri revision history listed');
    paint();
  };

  const snapshotShow = async (form) => {
    if (!caps.canManageSnapshots) {
      flash('FORBIDDEN', 'inspecting a snapshot needs system:snapshot');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      snapshot_id: String(data.get('snapshot_id') ?? '').trim(),
      uri: String(data.get('uri') ?? '').trim(),
    };
    const invalid = validateSnapshotShow(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const input = snapshotShowInput(fields);
    const result = await client.call('system.snapshot_show', input);
    if (result.ok) {
      state = applySnapshotShow(state, result.data ?? {});
    } else {
      flash(result.error.code, result.error.message);
    }
    snapshotsNote('system.snapshot_show', result, 'snapshot inspected');
    paint();
  };

  const snapshotDiff = async (form) => {
    if (!caps.canManageSnapshots) {
      flash('FORBIDDEN', 'diffing snapshots needs system:snapshot');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      base_manifest: String(data.get('base_manifest') ?? '').trim(),
      target_manifest: String(data.get('target_manifest') ?? '').trim(),
    };
    const invalid = validateSnapshotDiff(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const input = snapshotDiffInput(fields);
    const result = await client.call('system.snapshot_diff', input);
    if (result.ok) {
      state = applySnapshotDiff(state, result.data ?? {});
    } else {
      flash(result.error.code, result.error.message);
    }
    snapshotsNote('system.snapshot_diff', result, 'snapshot diff computed');
    paint();
  };

  const snapshotDiffPaths = async (form) => {
    if (!caps.canManageSnapshots) {
      flash('FORBIDDEN', 'listing diff paths needs system:snapshot');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      base_manifest: String(data.get('base_manifest') ?? '').trim(),
      target_manifest: String(data.get('target_manifest') ?? '').trim(),
      offset: String(data.get('offset') ?? '').trim(),
      limit: String(data.get('limit') ?? '').trim(),
    };
    const invalid = validateSnapshotDiffPaths(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const input = snapshotDiffPathsInput(fields);
    const result = await client.call('system.snapshot_diff_paths', input);
    if (result.ok) {
      state = applySnapshotDiffPaths(state, result.data ?? {});
    } else {
      flash(result.error.code, result.error.message);
    }
    snapshotsNote('system.snapshot_diff_paths', result, 'diff paths listed (paged)');
    paint();
  };

  const snapshotCommit = async (form) => {
    if (!caps.canManageSnapshots) {
      flash('FORBIDDEN', 'committing a snapshot needs system:snapshot');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      changes: String(data.get('changes') ?? ''),
      compact: String(data.get('compact') ?? ''),
    };
    const invalid = validateSnapshotCommit(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = snapshotCommitInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call(
      'system.snapshot_commit',
      prepared.input,
      { idempotencyKey: prepared.idempotencyKey },
    );
    const conflicted = !result.ok && assetConflict(result);
    if (result.ok) {
      state = applySnapshotCommit(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else if (!conflicted) {
      flash(result.error.code, result.error.message);
    }
    snapshotsNote('system.snapshot_commit', result, 'snapshot committed');
    paint();
  };

  const snapshotRestore = async (form) => {
    if (!caps.canManageSnapshots) {
      flash('FORBIDDEN', 'restoring a snapshot needs system:snapshot');
      return;
    }
    const data = new win.FormData(form);
    const id = String(data.get('snapshot_id') ?? '').trim();
    const invalid = validateSnapshotRestore({ snapshot_id: id });
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const armed = state.assets.snapshotRestoreArmed;
    if (!armed || armed.id !== id) {
      if (snapshotRestoreArmTimer) {
        win.clearTimeout(snapshotRestoreArmTimer);
        snapshotRestoreArmTimer = null;
      }
      state = {
        ...state,
        assets: { ...state.assets, snapshotRestoreArmed: { id, until: Date.now() + 30000 } },
      };
      paint();
      snapshotRestoreArmTimer = win.setTimeout(() => {
        snapshotRestoreArmTimer = null;
        state = { ...state, assets: { ...state.assets, snapshotRestoreArmed: null } };
        paint();
      }, 30000);
      return;
    }
    if (!typedIdConfirm(String(data.get('confirmId') ?? ''), id)) {
      flash('INVALID_ARGUMENT', 'type the snapshot id to confirm the restore');
      return;
    }
    if (snapshotRestoreArmTimer) {
      win.clearTimeout(snapshotRestoreArmTimer);
      snapshotRestoreArmTimer = null;
    }
    const prepared = snapshotRestoreInput({ snapshot_id: id });
    state = {
      ...state,
      assets: { ...state.assets, snapshotRestoreArmed: null },
      phase: 'saving',
    };
    paint();
    const result = await client.call(
      'system.snapshot_restore',
      prepared.input,
      { idempotencyKey: prepared.idempotencyKey },
    );
    const conflicted = !result.ok && assetConflict(result);
    if (result.ok) {
      state = applySnapshotRestore(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else if (!conflicted) {
      flash(result.error.code, result.error.message);
    }
    snapshotsNote('system.snapshot_restore', result, 'snapshot restored');
    paint();
  };

  const snapshotIgnoreRules = async (form) => {
    if (!caps.canManageSnapshots) {
      flash('FORBIDDEN', 'editing snapshot ignore rules needs system:snapshot');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      action: String(data.get('action') ?? ''),
      patterns: String(data.get('patterns') ?? ''),
    };
    const invalid = validateSnapshotIgnoreRules(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = snapshotIgnoreRulesInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call(
      'system.snapshot_ignore_rules',
      prepared.input,
      { idempotencyKey: prepared.idempotencyKey },
    );
    const conflicted = !result.ok && assetConflict(result);
    if (result.ok) {
      state = applySnapshotIgnoreRules(state, result.data ?? {});
      state = { ...state, phase: 'idle' };
    } else if (!conflicted) {
      flash(result.error.code, result.error.message);
    }
    snapshotsNote('system.snapshot_ignore_rules', result, 'snapshot ignore rules updated');
    paint();
  };

  // ---- kanban console (Track F, design §5.17) ----
  // Gate: kanban:read + kanban:write (caps.canManageKanban; I-4). Reads:
  // board_list, card_get. Writes: board_create, card_create, card_transition
  // (all idempotent; the transition is additionally etag-gated). The
  // transition verb is free-text — the state machine is validated by the
  // server and any rejection is shown as-is (V-8). There is no delete button:
  // the registry exposes no kanban-delete op (design §5.17, honesty).
  const kanbanNote = (op, result, okMessage) =>
    consoleNote('kanbanLastAction', op, result, okMessage);

  const kanbanBoardList = async (form) => {
    if (!caps.canManageKanban) {
      flash('FORBIDDEN', 'listing kanban boards needs kanban:read + kanban:write');
      return;
    }
    const data = new win.FormData(form);
    const invalid = validateKanbanBoardList();
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const input = kanbanBoardListInput();
    const result = await client.call('kanban.board_list', input);
    if (result.ok) {
      state = applyKanban(state, { data: result.data ?? {} }, 'board_list');
    } else {
      flash(result.error.code, result.error.message);
    }
    kanbanNote('kanban.board_list', result, 'kanban boards listed');
    paint();
  };

  const kanbanBoardCreate = async (form) => {
    if (!caps.canManageKanban) {
      flash('FORBIDDEN', 'creating a kanban board needs kanban:read + kanban:write');
      return;
    }
    const data = new win.FormData(form);
    const fields = { board_id: String(data.get('board_id') ?? '').trim() };
    const invalid = validateKanbanBoardCreate(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = kanbanBoardCreateInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call(
      'kanban.board_create',
      prepared.input,
      { idempotencyKey: prepared.idempotencyKey },
    );
    const conflicted = !result.ok && assetConflict(result);
    if (result.ok) {
      state = applyKanban(state, { data: result.data ?? {} }, 'board_create');
      state = { ...state, phase: 'idle' };
    } else if (!conflicted) {
      flash(result.error.code, result.error.message);
    }
    kanbanNote('kanban.board_create', result, 'kanban board created');
    paint();
  };

  const kanbanCardCreate = async (form) => {
    if (!caps.canManageKanban) {
      flash('FORBIDDEN', 'creating a kanban card needs kanban:read + kanban:write');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      board_id: String(data.get('board_id') ?? '').trim(),
      card_id: String(data.get('card_id') ?? '').trim(),
      title: String(data.get('title') ?? '').trim(),
      status: String(data.get('status') ?? '').trim(),
      goal: String(data.get('goal') ?? ''),
    };
    const invalid = validateKanbanCardCreate(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = kanbanCardCreateInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call(
      'kanban.card_create',
      prepared.input,
      { idempotencyKey: prepared.idempotencyKey },
    );
    const conflicted = !result.ok && assetConflict(result);
    if (result.ok) {
      state = applyKanban(state, { data: result.data ?? {} }, 'card_create');
      state = { ...state, phase: 'idle' };
    } else if (!conflicted) {
      flash(result.error.code, result.error.message);
    }
    kanbanNote('kanban.card_create', result, 'kanban card created');
    paint();
  };

  const kanbanCardGet = async (form) => {
    if (!caps.canManageKanban) {
      flash('FORBIDDEN', 'reading a kanban card needs kanban:read + kanban:write');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      board_id: String(data.get('board_id') ?? '').trim(),
      card_id: String(data.get('card_id') ?? '').trim(),
    };
    const invalid = validateKanbanCardGet(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const input = kanbanCardGetInput(fields);
    const result = await client.call('kanban.card_get', input);
    if (result.ok) {
      state = applyKanban(state, { data: result.data ?? {} }, 'card_get');
    } else {
      flash(result.error.code, result.error.message);
    }
    kanbanNote('kanban.card_get', result, 'kanban card read');
    paint();
  };

  const kanbanCardTransition = async (form) => {
    if (!caps.canManageKanban) {
      flash('FORBIDDEN', 'transitioning a kanban card needs kanban:read + kanban:write');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      board_id: String(data.get('board_id') ?? '').trim(),
      card_id: String(data.get('card_id') ?? '').trim(),
      transition: String(data.get('transition') ?? '').trim(),
      agent_id: String(data.get('agent_id') ?? '').trim(),
      note: String(data.get('note') ?? '').trim(),
    };
    const invalid = validateKanbanCardTransition(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = kanbanCardTransitionInput(fields);
    // Optimistic concurrency: the transition is guarded by the etag read from
    // `kanban.card_get`. The etag is not a field of the request input (the
    // request decodes with `deny_unknown_fields`); it rides the call context
    // (`expected_etag`). Without a fresh read of this exact card, the named
    // refusal points at the missing read rather than sending an unguarded
    // write.
    const selected = state.assets && state.assets.kanban && state.assets.kanban.selectedCard;
    if (!selected || selected.card_id !== fields.card_id || selected.board_id !== fields.board_id || !selected.etag) {
      flash(
        'INVALID_ARGUMENT',
        'the transition must be guarded by the card etag — read the card first (kanban.card_get); after a transition, re-read it (the write bumped the etag)',
      );
      return;
    }
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call(
      'kanban.card_transition',
      prepared.input,
      { idempotencyKey: prepared.idempotencyKey, expectedEtag: selected.etag },
    );
    const conflicted = !result.ok && assetConflict(result);
    if (result.ok) {
      state = applyKanban(state, { data: result.data ?? {} }, 'card_transition');
      state = { ...state, phase: 'idle' };
    } else if (!conflicted) {
      flash(result.error.code, result.error.message);
    }
    kanbanNote('kanban.card_transition', result, 'kanban card transitioned');
    paint();
  };

  const kanbanSelectBoard = (boardId) => {
    if (!caps.canManageKanban) return;
    state = selectKanbanBoard(state, boardId);
    paint();
  };

  // ---- documents console (admin surface) ----
  // The console never polls an ingest job (R3): the operator clicks the
  // "check again" button, and a blocked deletion is reported as-is, never
  // retried.
  const docIngest = async (form) => {
    if (!caps.canIngestDocuments) {
      flash('FORBIDDEN', 'ingesting needs document:index');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      url: String(data.get('url') ?? '').trim(),
      sourceRef: String(data.get('sourceRef') ?? '').trim(),
      mediaType: String(data.get('mediaType') ?? '').trim(),
      parserProfile: String(data.get('parserProfile') ?? '').trim(),
      revision: String(data.get('revision') ?? '').trim(),
      languageHint: String(data.get('languageHint') ?? '').trim(),
      schedule: String(data.get('schedule') ?? '').trim(),
    };
    const invalid = validateDocIngest(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = docIngestInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('document.ingest', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      const handle = result.data ?? {};
      state = {
        ...state,
        phase: 'idle',
        assets: {
          ...state.assets,
          docIngestJob: {
            jobId: handle.job_id ?? '',
            stage: handle.stage ?? '',
            canonicalCommitted: false,
          },
        },
      };
      // A schedule on the ingest form is a `document.watch` concern: chain
      // it after the ingest is accepted (a separate, contained op — a
      // refused watch never undoes the accepted ingest). The watch wire
      // needs BOTH a url and a source_ref, while the ingest form carries
      // exactly one of them, so the ref falls back to the ingest's
      // artifact_ref (the url itself when no ref was given). A ref-only
      // ingest has no url to poll: its watch is refused, contained.
      if (fields.schedule) {
        const watch = watchInput(
          fields.url,
          fields.sourceRef || fields.url,
          Number(fields.schedule),
        );
        if (!watch.error) await client.call('document.watch', watch.input);
      }
      await loadDocuments();
    } else {
      flash(result.error.code, result.error.message);
    }
    docNote('document.ingest', result, `job ${result.data?.job_id ?? ''} accepted`);
  };

  const checkDocIngestJob = async (jobId) => {
    if (!caps.canBrowseDocuments) return;
    const result = await client.call(
      'document.get_ingest_job',
      getIngestJobInput({ jobId }).input,
    );
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    const view = result.data ?? {};
    state = {
      ...state,
      assets: {
        ...state.assets,
        docIngestJob: {
          jobId: view.job_id ?? jobId,
          stage: view.stage ?? '',
          canonicalCommitted: Boolean(view.canonical_committed),
        },
      },
    };
    paint();
  };

  /**
   * Invoke a generic operation from a form with a `data-op` attribute.
   *
   * @param {HTMLFormElement} form
   * @param {string} operationId
   */
  const invokeGenericOp = async (form, operationId) => {
    // The panel renders one input control per template field (no JSON
    // textarea); the request body is rebuilt from the template so untouched
    // fields keep their default and every field carries its template type.
    let template;
    try {
      template = JSON.parse(form.dataset.template ?? '{}');
    } catch {
      flash('INVALID_ARGUMENT', 'the operation template is not valid');
      return;
    }
    const data = new win.FormData(form);
    let input;
    try {
      input = buildGenericInput(template, data.entries());
    } catch {
      flash('INVALID_ARGUMENT', 'a field value is invalid — numbers must be numeric, JSON record lists must be arrays, and row cells must match their column type');
      return;
    }
    state = { ...state, phase: 'saving' };
    paint();
    // Attach an idempotency key to every generic invoke: the gateway's gate
    // fires only on `Idempotency::Required` ops (a key on a `not_required`
    // op is ignored), so this unblocks the Required ones without changing
    // the others. The key's (operation, payload) identity is what makes a
    // retried call dedupe instead of double-applying.
    const result = await client.call(operationId, input, {
      idempotencyKey: genericInvokeKey(operationId, input),
    });
    if (!result.ok) {
      // flash() sets `phase: 'error'` and paints; do not reset the phase, or
      // the banner (rendered only while `phase === 'error'`) is hidden.
      flash(result.error.code, result.error.message);
      return;
    }
    // The panel declares which state slot its page renders (`data-result`);
    // the result lands there so the invoking page shows it immediately.
    const slot = form.dataset.result;
    if (slot && Object.prototype.hasOwnProperty.call(state, slot)) {
      state = { ...state, [slot]: result.data };
    }
    state = { ...state, phase: 'idle' };
    note(operationId, result, 'operation invoked');
    paint();
  };

  // ---- Database Intelligence console (DBAPI-01..06) ----
  // The console reports its mutations on its own audit line, like the other
  // domain consoles, so the operator can tell which console acted last.
  const dbNote = (op, result, okMessage) => {
    state = {
      ...state,
      assets: {
        ...state.assets,
        dbLastAction: {
          op,
          message:
            result.ok ? okMessage : `${result.error?.code ?? 'error'}: ${result.error?.message ?? 'failed'}`,
        },
      },
    };
  };

  // The boot list loader, guarded by its own scope. A failure here is silent
  // by design (the console's Refresh button is the explicit retry); the
  // gateway is the authority either way. `includeProfiles` reports the built
  // profile flag per connection — the boot loader omits it, so a fresh
  // connect+introspection can re-list with the flag to tell the truth.
  const loadDatabaseConnections = async (includeProfiles = false) => {
    if (!caps.canReadDatabase) return;
    const result = await client.call('database.connections', { include_profiles: includeProfiles });
    if (!result.ok) return;
    const connections = Array.isArray(result.data?.connections) ? result.data.connections : [];
    state = { ...state, dbConnections: connections };
  };

  const dbConnectionsList = async (form) => {
    if (!caps.canReadDatabase) {
      flash('FORBIDDEN', 'listing database connections needs database:read');
      return;
    }
    const data = new win.FormData(form);
    const input = { include_profiles: data.get('include_profiles') === 'on' };
    const result = await client.call('database.connections', input);
    if (result.ok) {
      const connections = Array.isArray(result.data?.connections) ? result.data.connections : [];
      state = { ...state, dbConnections: connections };
    } else {
      flash(result.error.code, result.error.message);
    }
    dbNote('database.connections', result, 'connections listed');
    paint();
  };

  const dbConnect = async (form) => {
    if (!caps.canConnectDatabase) {
      flash('FORBIDDEN', 'registering a database connection needs database:connect');
      return;
    }
    const data = new win.FormData(form);
    const engine = String(data.get('engine') ?? '').trim();
    const endpoint = String(data.get('endpoint') ?? '').trim();
    if (!engine || !endpoint) {
      flash('INVALID_ARGUMENT', 'engine and endpoint are required');
      return;
    }
    /** @type {Record<string, unknown>} */
    const input = { engine, endpoint, database: String(data.get('database') ?? '').trim() };
    const connectionId = String(data.get('connection_id') ?? '').trim();
    if (connectionId) input.connection_id = connectionId;
    // The credential travels over the wire for this call only; it is never
    // stored in state and never rendered.
    const credential = String(data.get('credential') ?? '');
    if (credential) input.credential = credential;
    state = { ...state, phase: 'saving' };
    paint();
    // Each submit is a new intent: a deterministic key would collide with an
    // earlier connect (same operation + payload) and replay its cached
    // result after a disconnect instead of registering again.
    const result = await client.call('database.connect', input, {
      idempotencyKey: `studio-db-connect-${Date.now()}`,
    });
    if (result.ok) {
      state = { ...state, phase: 'idle' };
      await loadDatabaseConnections();
      // The query flow needs a built profile (the gateway refuses a query
      // whose connection has none — "run database.profile first"); introspect
      // the fresh connection right away so "Run query" works without a second
      // manual step. A profile failure is not fatal: the honest notice stays
      // on the page and the manual "Get profile" button remains.
      const freshId = String(
        result.data?.connection_id ?? input.connection_id ?? '',
      ).trim();
      if (freshId && caps.canReadDatabase) {
        const profile = await client.call('database.profile', {
          connection_id: freshId,
          refresh: false,
        });
        if (profile.ok) {
          state = { ...state, dbResult: profile.data ?? null };
          // Re-list with the profile flag so the connections table reflects
          // the introspection that just happened (the boot loader omits it,
          // which would otherwise keep showing "not built").
          await loadDatabaseConnections(true);
        }
      }
    } else {
      flash(result.error.code, result.error.message);
    }
    dbNote('database.connect', result, 'connection registered');
    paint();
  };

  const dbDisconnect = async (form) => {
    if (!caps.canConnectDatabase) {
      flash('FORBIDDEN', 'removing a database connection needs database:connect');
      return;
    }
    const data = new win.FormData(form);
    const connectionId = String(data.get('disconnect') ?? '').trim();
    if (!connectionId) {
      flash('INVALID_ARGUMENT', 'a connection is required');
      return;
    }
    const input = { connection_id: connectionId };
    const result = await client.call('database.disconnect', input, {
      idempotencyKey: `studio-db-disconnect-${Date.now()}`,
    });
    if (result.ok) {
      state = { ...state, dbConnections: (state.dbConnections ?? []).filter((c) => c.connection_id !== connectionId) };
      await loadDatabaseConnections();
    } else {
      flash(result.error.code, result.error.message);
    }
    dbNote('database.disconnect', result, 'connection removed');
    paint();
  };

  const dbProfile = async (form) => {
    if (!caps.canReadDatabase) {
      flash('FORBIDDEN', 'reading a database profile needs database:read');
      return;
    }
    const data = new win.FormData(form);
    const connectionId = String(data.get('profile') ?? '').trim();
    if (!connectionId) {
      flash('INVALID_ARGUMENT', 'a connection is required');
      return;
    }
    const input = { connection_id: connectionId, refresh: data.get('refresh') === 'on' };
    const result = await client.call('database.profile', input);
    if (result.ok) {
      state = { ...state, dbResult: result.data ?? null };
    } else {
      flash(result.error.code, result.error.message);
    }
    dbNote('database.profile', result, 'profile read');
    paint();
  };

  const dbQuery = async (form) => {
    if (!caps.canQueryDatabase) {
      flash('FORBIDDEN', 'querying a database needs database:query');
      return;
    }
    const data = new win.FormData(form);
    const connectionId = String(data.get('connection') ?? '').trim();
    const query = String(data.get('query') ?? '').trim();
    if (!connectionId || !query) {
      flash('INVALID_ARGUMENT', 'a connection and a question (or SELECT) are required');
      return;
    }
    /** @type {Record<string, unknown>} */
    const input = { connection_id: connectionId, query };
    const maxRowsRaw = String(data.get('max_rows') ?? '').trim();
    if (maxRowsRaw) {
      const maxRows = Number(maxRowsRaw);
      if (!Number.isInteger(maxRows) || maxRows < 0) {
        flash('INVALID_ARGUMENT', 'max_rows must be a non-negative integer');
        return;
      }
      input.max_rows = maxRows;
    }
    const result = await client.call('database.query', input);
    if (result.ok) {
      state = { ...state, dbResult: result.data ?? null };
    } else {
      flash(result.error.code, result.error.message);
    }
    dbNote('database.query', result, 'query executed');
    paint();
  };

  const dbGenerate = async (form) => {
    if (!caps.canQueryDatabase) {
      flash('FORBIDDEN', 'generating grounded content needs database:query');
      return;
    }
    const data = new win.FormData(form);
    const connectionId = String(data.get('connection') ?? '').trim();
    const query = String(data.get('query') ?? '').trim();
    if (!connectionId || !query) {
      flash('INVALID_ARGUMENT', 'a connection and a question (or SELECT) are required');
      return;
    }
    /** @type {Record<string, unknown>} */
    const input = { connection_id: connectionId, query };
    const instruction = String(data.get('instruction') ?? '').trim();
    if (instruction) input.instruction = instruction;
    const maxRowsRaw = String(data.get('max_rows') ?? '').trim();
    if (maxRowsRaw) {
      const maxRows = Number(maxRowsRaw);
      if (!Number.isInteger(maxRows) || maxRows < 0) {
        flash('INVALID_ARGUMENT', 'max_rows must be a non-negative integer');
        return;
      }
      input.max_rows = maxRows;
    }
    const result = await client.call('database.generate', input);
    if (result.ok) {
      state = { ...state, dbResult: result.data ?? null };
    } else {
      flash(result.error.code, result.error.message);
    }
    dbNote('database.generate', result, 'content generated');
    paint();
  };

  // ---- Models & configuration console ----
  const settingsNote = (op, result, okMessage) => {
    state = {
      ...state,
      settings: {
        ...(state.settings ?? {}),
        lastAction: {
          op,
          message:
            result.ok ? okMessage : `${result.error?.code ?? 'error'}: ${result.error?.message ?? 'failed'}`,
        },
      },
    };
  };

  // The status refresh pulls both gateway reports: `system.capabilities`
  // (model wiring, adapters, operation counts) and `system.storage_status`
  // (the profile actually serving reads). A storage refusal does not hide
  // the capabilities snapshot — the status block shows what arrived.
  // The settings editors prefill from the resolved config, so entering the
  // page pulls the read once — the operator sees the current values without
  // pressing "Read ukma.json" first. The pull happens only when the page has
  // no snapshot yet (a manual read still refreshes it), and a failure stays
  // silent: the editors simply start blank, and the manual button remains.
  const settingsAutoLoad = async () => {
    if (!caps.canReadSystem || state.view !== 'settings') return;
    if (state.configFile) return;
    const result = await client.call('system.config_get', {});
    if (result.ok) {
      state = { ...state, configFile: result.data ?? null };
      paint();
    }
  };

  const settingsCapabilities = async () => {
    if (!caps.canReadSystem) {
      flash('FORBIDDEN', 'reading gateway capabilities needs system:read');
      return;
    }
    const result = await client.call('system.capabilities', {});
    let storage = null;
    let storageResult = null;
    if (result.ok) {
      storageResult = await client.call('system.storage_status', {});
      if (storageResult.ok) storage = storageResult.data ?? null;
    }
    if (result.ok) {
      state = {
        ...state,
        settings: {
          ...(state.settings ?? {}),
          capabilities: result.data ?? null,
          storageStatus: storage,
        },
      };
    } else {
      flash(result.error.code, result.error.message);
    }
    settingsNote(
      'system.capabilities',
      result,
      storage ? 'status refreshed (capabilities + storage)' : 'capabilities refreshed',
    );
    paint();
  };

  const settingsConfigSet = async (form) => {
    if (!caps.canManageConfig) {
      flash('FORBIDDEN', 'writing configuration keys needs system:manage');
      return;
    }
    const data = new win.FormData(form);
    const key = String(data.get('key') ?? '').trim();
    if (!key) {
      flash('INVALID_ARGUMENT', 'a configuration key is required');
      return;
    }
    // The value form is typed: a dropdown picks string/number/boolean/json,
    // the typed field covers the scalars, and the JSON field only applies to
    // type "json" (objects/arrays).
    const valueType = String(data.get('value_type') ?? 'string');
    let value;
    try {
      value = parseConfigValue(
        valueType,
        data.get('value') ?? '',
        data.get('value_json') ?? '',
      );
    } catch {
      flash('INVALID_ARGUMENT', 'the value is not valid for the selected type');
      return;
    }
    /** @type {Record<string, unknown>} */
    const input = { key, value };
    // The gateway promotes an inline `expected_etag` into the request context
    // (gateway.rs), which is how an etag-gated op gets its guard from a form.
    const etag = String(data.get('expected_etag') ?? '').trim();
    if (etag) input.expected_etag = etag;
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('system.update_configuration', input, {
      idempotencyKey: `studio-config-${Date.now()}`,
    });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
    }
    settingsNote('system.update_configuration', result, `configuration key ${key} set`);
    state = { ...state, phase: result.ok ? 'idle' : state.phase };
    paint();
  };

  // The unified config write (SYS-54): a typed form with one fieldset per
  // section. Only the fields the operator filled in travel in the merge body
  // (`section.field` names); blank means "keep the current value". The
  // gateway's typed decode (deny_unknown_fields) rejects unknown sections and
  // plaintext credentials regardless. A fresh idempotency key per submit —
  // each submit is a new intent (a deterministic key would replay the
  // recorded result after a later edit instead of writing again).
  //
  // Numeric fields arrive as strings from FormData; an empty numeric input
  // means "keep" (omitted), a filled one is coerced to an integer so the
  // wire type matches the schema.
  const CONFIG_FORM_NUMERIC = new Set([
    'llm.timeout_secs',
    'llm.gateway_port',
    'embedding.dimension',
    'gateway.port',
    'daemon.poll_secs',
    'daemon.idle_secs',
  ]);
  // The boolean fields arrive as "true"/"false" strings from the select; the
  // wire schema wants real booleans.
  const CONFIG_FORM_BOOL = new Set(['encryption.required']);

  const settingsConfigFormSet = async (form) => {
    if (!caps.canManageConfig) {
      flash('FORBIDDEN', 'writing the unified configuration needs system:manage');
      return;
    }
    const data = new win.FormData(form);
    /** @type {Record<string, Record<string, unknown>>} */
    const sections = {};
    for (const [name, raw] of data.entries()) {
      const dot = name.indexOf('.');
      if (dot < 1) continue;
      const section = name.slice(0, dot);
      const field = name.slice(dot + 1);
      const value = String(raw ?? '').trim();
      if (!value) continue; // blank keeps the current value
      const coerced = CONFIG_FORM_NUMERIC.has(name)
        ? Number(value)
        : CONFIG_FORM_BOOL.has(name)
          ? value === 'true'
          : value;
      if (CONFIG_FORM_NUMERIC.has(name) && !Number.isFinite(coerced)) {
        flash('INVALID_ARGUMENT', `the field ${name} must be a number`);
        return;
      }
      (sections[section] ??= {})[field] = coerced;
    }
    if (Object.keys(sections).length === 0) {
      flash('INVALID_ARGUMENT', 'fill in at least one field to write');
      return;
    }
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('system.config_set', sections, {
      idempotencyKey: `studio-config-form-${Date.now()}`,
    });
    if (!result.ok) {
      // flash() sets `phase: 'error'` and paints; do not reset the phase, or
      // the banner (rendered only while `phase === 'error'`) is hidden.
      flash(result.error.code, result.error.message);
      return;
    }
    settingsNote(
      'system.config_set',
      result,
      `configuration file written (${Object.keys(sections).join(', ')}) — effective at next gateway boot`,
    );
    // The write response is not the resolved view; re-read so the page shows
    // what is now on disk.
    const refreshed = await client.call('system.config_get', {});
    if (refreshed.ok) {
      state = { ...state, configFile: refreshed.data ?? null };
    }
    state = { ...state, phase: 'idle' };
    paint();
  };

  // The typed storage-profile editor: a wrapper around `system.config_set`
  // for the `profile` section. Only the backend field matching the selected
  // kind travels in the merge body — switching kind never sends (and the
  // field-level merge never erases) the previous backend's URL. A fresh
  // idempotency key per submit, then a re-read so the page shows what is
  // now on disk.
  const settingsProfileSet = async (form) => {
    if (!caps.canManageConfig) {
      flash('FORBIDDEN', 'writing the unified configuration needs system:manage');
      return;
    }
    const data = new win.FormData(form);
    const kind = String(data.get('profile_kind') ?? '').trim();
    if (!['memory', 'embedded', 'sqlite', 'postgres', 'mysql'].includes(kind)) {
      flash('INVALID_ARGUMENT', 'kind must be memory, embedded, sqlite, postgres or mysql');
      return;
    }
    /** @type {Record<string, unknown>} */
    const profile = { kind };
    // `db_path` serves both the sqlite and the embedded backend (one storage
    // file field, shared by the two kinds).
    const backendField = {
      embedded: 'db_path',
      sqlite: 'db_path',
      postgres: 'postgres_url',
      mysql: 'mysql_url',
    }[kind];
    if (backendField) {
      let value = String(data.get(backendField) ?? '').trim();
      // The shared-mode block prefills `db_path`; if the operator typed only
      // the shared directory, derive the same path here (belt and braces —
      // the input handler normally fills the field already). The derived
      // `<dir>/ukma-team.sqlite` shape is the sqlite team deployment; the
      // embedded store keeps whatever path the operator typed.
      if (!value && backendField === 'db_path' && kind === 'sqlite') {
        const sharedDir = String(data.get('shared_dir') ?? '').trim();
        if (sharedDir) value = `${sharedDir.replace(/[\\/]+$/, '')}/ukma-team.sqlite`;
      }
      if (value) profile[backendField] = value;
    }
    for (const name of ['tenant_id', 'project_id', 'qdrant_url', 'neo4j_url']) {
      const value = String(data.get(name) ?? '').trim();
      if (value) profile[name] = value;
    }
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('system.config_set', { profile }, {
      idempotencyKey: `studio-config-profile-${Date.now()}`,
    });
    if (!result.ok) {
      // flash() sets `phase: 'error'` and paints; do not reset the phase.
      flash(result.error.code, result.error.message);
      return;
    }
    settingsNote(
      'system.config_set',
      result,
      'storage profile written — effective at next gateway boot',
    );
    const refreshed = await client.call('system.config_get', {});
    if (refreshed.ok) {
      state = { ...state, configFile: refreshed.data ?? null };
    }
    state = { ...state, phase: 'idle' };
    paint();
  };

  /**
   * Dedicated handler for the code symbol find form.
   *
   * @param {HTMLFormElement} form
   */
  const codeFindSymbols = async (form) => {
    if (!caps.canReadCode) {
      flash('FORBIDDEN', 'code symbol lookup needs code:read');
      return;
    }
    const data = new win.FormData(form);
    const name = String(data.get('name') ?? '').trim();
    const kind = String(data.get('kind') ?? '').trim();
    const repositoryId = String(data.get('repositoryId') ?? '').trim() || 'default';
    const revision = String(data.get('revision') ?? '').trim() || '@cwd';
    if (!name) {
      flash('INVALID_ARGUMENT', 'symbol name is required');
      return;
    }
    // The registry schema is `{query, repository_id, revision, kinds, page}`.
    const input = {
      query: name,
      repository_id: repositoryId,
      revision,
      kinds: kind ? [kind] : [],
      page: { limit: 20 },
      language: null,
      path_glob: null,
    };
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('code.find_symbols', input);
    if (!result.ok) {
      // `flash` paints the error banner — no repaint after it (see the pin
      // note below `codeFindSymbols`).
      flash(result.error.code, result.error.message);
      return;
    }
    state = { ...state, codeSymbols: result.data, phase: 'idle' };
    note('code.find_symbols', result, `${result.data?.items?.length ?? 0} symbol(s) found`);
    paint();
  };

  // Regression pin (browser test K5): the two failure paths above must not
  // repaint after `flash` — a second paint with `phase: 'idle'` wipes the
  // error banner the flash just rendered, so a refused lookup looked like an
  // empty result ("No result yet") with no explanation. `flash` paints; the
  // handlers stop there.

  const docReindex = async (form) => {
    if (!caps.canIngestDocuments) {
      flash('FORBIDDEN', 'reindexing needs document:index');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      documentId: String(data.get('documentId') ?? '').trim(),
      mode: String(data.get('mode') ?? '').trim(),
    };
    const invalid = validateDocReindex(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = docReindexInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('document.reindex', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    docNote('document.reindex', result, 'reindex accepted');
  };

  const docSetTags = async (form) => {
    if (!caps.canIngestDocuments) {
      flash('FORBIDDEN', 'setting tags needs document:index');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      documentId: String(data.get('documentId') ?? '').trim(),
      tags: String(data.get('tags') ?? ''),
    };
    const invalid = validateDocTags(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = docSetTagsInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('document.set_tags', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    docNote('document.set_tags', result, 'tags replaced');
  };

  const docBatchSetTags = async (form) => {
    if (!caps.canIngestDocuments) {
      flash('FORBIDDEN', 'a batch set of tags needs document:index');
      return;
    }
    const data = new win.FormData(form);
    const lines = String(data.get('lines') ?? '');
    const invalid = validateDocBatchTags(lines);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = docBatchSetTagsInput(lines);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('document.batch_set_tags', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    docNote('document.batch_set_tags', result, `${prepared.input.entries.length} document(s) tagged`);
  };

  const docSetAttrs = async (form) => {
    if (!caps.canIngestDocuments) {
      flash('FORBIDDEN', 'setting attributes needs document:index');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      documentId: String(data.get('documentId') ?? '').trim(),
      attrs: String(data.get('attrs') ?? ''),
    };
    const invalid = validateDocAttrs(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = docSetAttrsInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('document.set_attrs', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    docNote('document.set_attrs', result, 'attributes replaced');
  };

  // The two-step armed confirm for `document.remove_source`: the first
  // submit arms (30s), the second within the window sends — and only when
  // the operator typed the id verbatim.
  let docRemoveArmTimer = null;
  const docRemove = async (form) => {
    if (!caps.canRemoveSources) {
      flash('FORBIDDEN', 'removing a source needs document:index_admin');
      return;
    }
    const data = new win.FormData(form);
    const id = String(data.get('documentId') ?? '').trim();
    const invalid = validateDocRemove({ documentId: id });
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const armed = state.assets.docRemoveArmed;
    if (!armed || armed.id !== id) {
      if (docRemoveArmTimer) {
        win.clearTimeout(docRemoveArmTimer);
        docRemoveArmTimer = null;
      }
      state = {
        ...state,
        assets: { ...state.assets, docRemoveArmed: { id, until: Date.now() + 30000 } },
      };
      paint();
      docRemoveArmTimer = win.setTimeout(() => {
        docRemoveArmTimer = null;
        state = { ...state, assets: { ...state.assets, docRemoveArmed: null } };
        paint();
      }, 30000);
      return;
    }
    if (!typedIdConfirm(String(data.get('confirmId') ?? ''), id)) {
      flash('INVALID_ARGUMENT', 'type the document id to confirm the removal');
      return;
    }
    if (docRemoveArmTimer) {
      win.clearTimeout(docRemoveArmTimer);
      docRemoveArmTimer = null;
    }
    const prepared = docRemoveInput({ documentId: id });
    state = {
      ...state,
      assets: { ...state.assets, docRemoveArmed: null },
      phase: 'saving',
    };
    paint();
    const result = await client.call('document.remove_source', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    docNote('document.remove_source', result, 'source removed (a tombstone remains)');
    if (result.ok) await loadDocuments();
  };

  const docParsePreview = async (form) => {
    if (!caps.canAnalyzeDocuments) {
      flash('FORBIDDEN', 'a parse preview needs document:analyze');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      url: String(data.get('url') ?? '').trim(),
      sourceRef: String(data.get('sourceRef') ?? '').trim(),
      mediaType: String(data.get('mediaType') ?? '').trim(),
      parserProfile: String(data.get('parserProfile') ?? '').trim(),
      maxBytes: String(data.get('maxBytes') ?? '').trim(),
    };
    const invalid = validateDocParsePreview(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = docParsePreviewInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('document.parse_preview', prepared.input);
    if (result.ok) {
      state = {
        ...state,
        phase: 'idle',
        assets: { ...state.assets, docPreview: result.data ?? null },
      };
    } else {
      flash(result.error.code, result.error.message);
    }
    docNote('document.parse_preview', result, 'preview rendered (nothing persisted)');
  };

  const docSearch = async (form) => {
    if (!caps.canBrowseDocuments) {
      flash('FORBIDDEN', 'searching needs document:read');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      query: String(data.get('query') ?? '').trim(),
      documentRefs: String(data.get('documentRefs') ?? ''),
      languages: String(data.get('languages') ?? ''),
    };
    const invalid = validateDocSearch(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call(
      'document.search',
      docSearchInput(fields, who).input,
    );
    if (result.ok) {
      state = {
        ...state,
        assets: { ...state.assets, docSearch: result.data ?? null },
      };
    } else {
      flash(result.error.code, result.error.message);
    }
    docNote('document.search', result, `${result.data?.items?.length ?? 0} hit(s)`);
  };

  // ---- skills console (admin surface) ----
  // Two create surfaces, side by side (Q1): the direct store and the
  // procedure pipeline. There is no update or remove — the W-4.5
  // sole-mutation-entry policy refuses both, so the console does not offer
  // them (I-4: no button that always fails).
  const skillCreate = async (form) => {
    if (!caps.canManageSkills) {
      flash('FORBIDDEN', 'creating a skill needs skill:write');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      skillId: String(data.get('skillId') ?? '').trim(),
      name: String(data.get('name') ?? '').trim(),
      source: String(data.get('source') ?? '').trim(),
      content: String(data.get('content') ?? ''),
    };
    const invalid = validateSkillCreate(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = skillCreateInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('skill.create', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    skillNote('skill.create', result, 'skill stored (direct store)');
    if (result.ok) await loadDirectSkills();
  };

  const skillRegister = async (form) => {
    if (!caps.canRegisterSkill) {
      flash('FORBIDDEN', 'registering a skill needs memory:procedure_write');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      name: String(data.get('name') ?? '').trim(),
      description: String(data.get('description') ?? '').trim(),
      requires: String(data.get('requires') ?? ''),
      body: String(data.get('body') ?? ''),
    };
    const invalid = validateSkillRegister(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const prepared = skillRegisterInput(fields);
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('memory.skill_register', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (result.ok) {
      state = { ...state, phase: 'idle' };
    } else {
      flash(result.error.code, result.error.message);
    }
    skillNote('memory.skill_register', result, 'skill registered (procedure pipeline)');
    if (result.ok) await loadSkills();
  };

  const skillValidate = async (form) => {
    if (!caps.canBrowse) {
      flash('FORBIDDEN', 'validating a skill body needs memory:read');
      return;
    }
    const data = new win.FormData(form);
    const fields = { body: String(data.get('body') ?? '') };
    const invalid = validateSkillValidate(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call(
      'memory.skill_validate',
      skillValidateInput(fields).input,
    );
    if (result.ok) {
      state = {
        ...state,
        assets: { ...state.assets, skillValidate: result.data ?? null },
      };
    } else {
      flash(result.error.code, result.error.message);
    }
    skillNote('memory.skill_validate', result, result.data?.valid ? 'valid' : 'violations found');
    paint();
  };

  const skillAudit = async (form) => {
    if (!caps.canBrowse) {
      flash('FORBIDDEN', 'auditing a skill needs memory:read');
      return;
    }
    const data = new win.FormData(form);
    const fields = { name: String(data.get('name') ?? '').trim() };
    const invalid = validateSkillAudit(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call(
      'memory.skill_audit',
      skillAuditInput(fields).input,
    );
    if (result.ok) {
      state = {
        ...state,
        assets: { ...state.assets, skillAudit: result.data ?? null },
      };
    } else {
      flash(result.error.code, result.error.message);
    }
    skillNote('memory.skill_audit', result, 'audit shown');
    paint();
  };

  const skillFind = async (form) => {
    if (!caps.canBrowse) {
      flash('FORBIDDEN', 'finding skills needs memory:read');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      query: String(data.get('query') ?? '').trim(),
      maxResults: String(data.get('maxResults') ?? '').trim(),
    };
    const invalid = validateSkillFind(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call(
      'memory.skill_find',
      skillFindInput(fields).input,
    );
    const hits = Array.isArray(result.data?.hits) ? result.data.hits : [];
    const query = fields.query.toLowerCase();
    const directHits = caps.canReadSkills
      ? (state.directSkills ?? [])
          .filter((skill) =>
            [skill.name, skill.skill_id, skill.source, skill.content]
              .filter(Boolean)
              .some((value) => String(value).toLowerCase().includes(query)),
          )
          .slice(0, 20)
      : [];
    if (result.ok) {
      state = {
        ...state,
        assets: { ...state.assets, skillFind: hits, skillFindDirect: directHits },
      };
    } else {
      flash(result.error.code, result.error.message);
      state = {
        ...state,
        assets: { ...state.assets, skillFindDirect: directHits },
      };
    }
    skillNote('memory.skill_find', result, `${hits.length} hit(s)`);
    paint();
  };

  const requireKeyAdmin = (op) => {
    if (!caps.canKeyAdmin) {
      flash('FORBIDDEN', `${op} needs system:key_admin`);
      return false;
    }
    return true;
  };

  const registerWatch = async (form) => {
    if (!caps.canManageWatches) {
      flash('FORBIDDEN', 'watching needs document:index');
      return;
    }
    const data = new win.FormData(form);
    const prepared = watchInput(
      String(data.get('url') ?? ''),
      String(data.get('source_ref') ?? ''),
      Number(data.get('schedule') ?? 3600),
    );
    if (prepared.error) {
      flash('INVALID_ARGUMENT', prepared.error);
      return;
    }
    const result = await client.call('document.watch', prepared.input);
    note('document.watch', result, 'watch registered');
    if (!result.ok) {
      paint();
      return;
    }
    await loadWatches();
    paint();
  };

  const unwatch = async (watchId) => {
    if (!caps.canManageWatches) {
      flash('FORBIDDEN', 'unwatching needs document:index');
      return;
    }
    const result = await client.call('document.unwatch', { watch_id: watchId });
    note('document.unwatch', result, `watch ${watchId} removed`);
    if (result.ok) await loadWatches();
    paint();
  };

  const compile = async (form) => {
    const data = new win.FormData(form);
    const prepared = compileInput(
      String(data.get('kind') ?? 'wiki'),
      String(data.get('since') ?? ''),
    );
    if (prepared.error) {
      flash('INVALID_ARGUMENT', prepared.error);
      return;
    }
    const result = await client.call('memory.compile_context', prepared.input);
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = applyCompile(state, result.data ?? {});
    paint();
  };

  const loadAclGroups = async (accountId) => {
    const result = await client.call('system.group_list', { account_id: accountId });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = { ...applyAclGroups(state, result.data ?? {}), acl: { ...state.acl, selectedGroupId: null } };
  };

  const aclListGroups = async (form) => {
    if (!requireKeyAdmin('listing groups')) return;
    const data = new win.FormData(form);
    const accountId = String(data.get('account_id') ?? '').trim();
    if (!accountId) {
      flash('INVALID_ARGUMENT', 'an account id is required');
      return;
    }
    await loadAclGroups(accountId);
    paint();
  };

  const aclCreateGroup = async (form) => {
    if (!requireKeyAdmin('creating a group')) return;
    const data = new win.FormData(form);
    const accountId = String(data.get('account_id') ?? '').trim();
    const groupId = String(data.get('group_id') ?? '').trim();
    const name = String(data.get('name') ?? '').trim();
    if (!accountId || !groupId || !name) {
      flash('INVALID_ARGUMENT', 'account, group and name are required');
      return;
    }
    const result = await client.call('system.group_create', {
      account_id: accountId,
      group_id: groupId,
      name,
    }, { idempotencyKey: `studio-acl-group-${groupId}` });
    note('system.group_create', result, `group ${groupId} created`);
    if (result.ok) await loadAclGroups(accountId);
    paint();
  };

  const aclSelectGroup = async (groupId) => {
    state = selectAclGroup(state, groupId);
    const result = await client.call('system.group_members', {
      group_id: groupId,
      action: 'list',
    });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = applyAclMembers(state, result.data ?? {});
    paint();
  };

  const aclMemberAction = async (form, action) => {
    if (!requireKeyAdmin('changing group membership')) return;
    if (!state.acl.selectedGroupId) {
      flash('INVALID_ARGUMENT', 'select a group first');
      return;
    }
    const data = new win.FormData(form);
    const userId = String(data.get('user_id') ?? '').trim();
    if (!userId) {
      flash('INVALID_ARGUMENT', 'a user id is required');
      return;
    }
    const result = await client.call('system.group_members', {
      group_id: state.acl.selectedGroupId,
      action,
      user_id: userId,
    });
    note(`system.group_members (${action})`, result, `membership ${action}ed`);
    if (result.ok) {
      state = applyAclMembers(state, result.data ?? {});
    }
    paint();
  };

  const aclRemoveMember = async (userId) => {
    if (!requireKeyAdmin('changing group membership')) return;
    if (!state.acl.selectedGroupId) {
      flash('INVALID_ARGUMENT', 'select a group first');
      return;
    }
    const result = await client.call('system.group_members', {
      group_id: state.acl.selectedGroupId,
      action: 'remove',
      user_id: userId,
    });
    note('system.group_members (remove)', result, `member ${userId} removed`);
    if (result.ok) {
      state = applyAclMembers(state, result.data ?? {});
    }
    paint();
  };

  const aclDeleteGroup = async (groupId) => {
    if (!requireKeyAdmin('deleting a group')) return;
    const result = await client.call('system.group_delete', { group_id: groupId });
    note('system.group_delete', result, `group ${groupId} deleted`);
    if (result.ok) {
      state = { ...state, acl: { ...state.acl, selectedGroupId: null, members: null } };
      const form = root.querySelector('[data-form="acl-select"]');
      if (form) await aclListGroups(form);
    }
    paint();
  };

  const aclGrant = async (form) => {
    if (!requireKeyAdmin('granting an ACL')) return;
    const data = new win.FormData(form);
    const actions = [...data.getAll('actions')].map(String);
    const prepared = {
      accountId: String(data.get('account_id') ?? '').trim(),
      grantId: String(data.get('grant_id') ?? '').trim(),
      prefix: String(data.get('prefix') ?? '').trim(),
      actions,
      group: String(data.get('group') ?? '').trim() || undefined,
    };
    const invalid = validateAclGrant(prepared);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const input = {
      account_id: prepared.accountId,
      grant_id: prepared.grantId,
      prefix: prepared.prefix,
      actions,
    };
    if (prepared.group) input.group = prepared.group;
    const result = await client.call('system.acl_grant', input, {
      idempotencyKey: `studio-acl-grant-${prepared.grantId}`,
    });
    note('system.acl_grant', result, `grant ${prepared.grantId} issued`);
    if (result.ok) state = recordAclGrant(state, result.data ?? {});
    paint();
  };

  const aclRevoke = async (grantId) => {
    if (!requireKeyAdmin('revoking a grant')) return;
    const result = await client.call('system.acl_revoke', { grant_id: grantId });
    note('system.acl_revoke', result, `grant ${grantId} revoked`);
    if (result.ok) state = markAclGrantRevoked(state, grantId);
    paint();
  };

  const createAccount = async (form) => {
    if (!requireKeyAdmin('creating an account')) return;
    const data = new win.FormData(form);
    const fields = {
      accountId: String(data.get('account_id') ?? '').trim(),
      tenantId: String(data.get('tenant_id') ?? '').trim(),
      name: String(data.get('name') ?? '').trim(),
    };
    const invalid = validateAccountCreate(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call('system.account_create', {
      account_id: fields.accountId,
      tenant_id: fields.tenantId,
      name: fields.name,
    }, { idempotencyKey: `studio-account-${fields.accountId}` });
    note('system.account_create', result, `account ${fields.accountId} created`);
    if (result.ok) await loadAccounts();
    paint();
  };

  const createUser = async (form) => {
    if (!requireKeyAdmin('creating a user')) return;
    if (!state.admin?.selectedAccountId) {
      flash('INVALID_ARGUMENT', 'select an account first');
      return;
    }
    const data = new win.FormData(form);
    const fields = {
      accountId: state.admin.selectedAccountId,
      userId: String(data.get('user_id') ?? '').trim(),
      name: String(data.get('name') ?? '').trim(),
      role: String(data.get('role') ?? '').trim(),
    };
    const invalid = validateUserCreate(fields);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call('system.user_create', {
      account_id: fields.accountId,
      user_id: fields.userId,
      name: fields.name,
      role: fields.role,
    }, { idempotencyKey: `studio-user-${fields.userId}` });
    note('system.user_create', result, `user ${fields.userId} created`);
    if (result.ok) await openAccount(fields.accountId);
    paint();
  };

  const freezeUser = async (accountId, userId, action) => {
    if (!requireKeyAdmin(`freezing a user`)) return;
    const invalid = validateUserFreeze({ accountId, userId, action });
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call('system.user_freeze', {
      account_id: accountId,
      user_id: userId,
      action,
    });
    note('system.user_freeze', result, `user ${userId} ${action}d`);
    paint();
  };

  const issueKey = async (form) => {
    if (!requireKeyAdmin('issuing a key')) return;
    const data = new win.FormData(form);
    const prepared = keyIssueInput({
      userId: String(data.get('user_id') ?? '').trim(),
      keyId: String(data.get('key_id') ?? '').trim(),
      scopes: String(data.get('scopes') ?? ''),
    });
    if (prepared.error) {
      flash('INVALID_ARGUMENT', prepared.error);
      return;
    }
    const result = await client.call('system.key_issue', prepared.input, {
      idempotencyKey: `studio-key-${prepared.input.key_id}`,
    });
    note('system.key_issue', result, `key ${prepared.input.key_id} issued`);
    // The clear text is returned exactly once: show it, never persist it.
    if (result.ok) {
      state = {
        ...state,
        issuedKey: { key_id: result.data?.key_id ?? '', api_key: result.data?.api_key ?? '' },
      };
    }
    paint();
  };

  const revokeKey = async (form) => {
    if (!requireKeyAdmin('revoking a key')) return;
    const data = new win.FormData(form);
    const keyId = String(data.get('key_id') ?? '').trim();
    const invalid = validateKeyRevoke(keyId);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call(
      'system.key_revoke',
      { key_id: keyId },
      { idempotencyKey: `studio-key-revoke-${keyId}` },
    );
    note('system.key_revoke', result, `key ${keyId} revoked`);
    paint();
  };

  const forgetKey = () => {
    state = { ...state, issuedKey: null };
    paint();
  };

  // ---- Track C: the connection console (gateway keys + OAuth clients) ----

  const loadGatewayKeys = async () => {
    if (!caps.canSeeLogs) return;
    const result = await client.call('gateway.key_list', {});
    if (!result.ok) return;
    state = applyGatewayKeys(state, result.data ?? {});
  };

  const issueGatewayKey = async (form) => {
    if (!caps.canGatewayWrite) {
      flash('FORBIDDEN', 'issuing a gateway key needs gateway:write');
      return;
    }
    const data = new win.FormData(form);
    const label = String(data.get('label') ?? '').trim();
    // Same registry requirement as the gateway-resources console: the write
    // is refused with INVALID_SCHEMA unless it carries an idempotency key.
    const result = await client.call(
      'gateway.key_issue',
      {
        label: label || undefined,
        capture_enabled: false,
      },
      { idempotencyKey: `studio-gw-key-${Date.now()}-${Math.random().toString(36).slice(2, 10)}` },
    );
    note('gateway.key_issue', result, 'gateway key issued');
    if (result.ok) {
      state = rememberGatewayKeySecret(state, {
        key_id: result.data?.key_id ?? '',
        secret: result.data?.secret ?? '',
      });
      await loadGatewayKeys();
    }
    paint();
  };

  const revokeGatewayKey = async (keyId) => {
    if (!caps.canGatewayWrite) {
      flash('FORBIDDEN', 'revoking a gateway key needs gateway:write');
      return;
    }
    const result = await client.call(
      'gateway.key_revoke',
      { key_id: keyId },
      { idempotencyKey: `studio-gw-key-revoke-${keyId}-${Date.now()}` },
    );
    note('gateway.key_revoke', result, `gateway key ${keyId} revoked`);
    if (result.ok) await loadGatewayKeys();
    paint();
  };

  const forgetGatewayKey = () => {
    state = forgetGatewayKeySecret(state);
    paint();
  };

  const loadOauthClients = async () => {
    if (!caps.canReadSystem) return;
    const result = await client.call('oauth.client_list', {});
    if (!result.ok) return;
    state = applyOauthClients(state, result.data ?? {});
  };

  const registerOauthClient = async (form) => {
    if (!caps.canExport) {
      flash('FORBIDDEN', 'registering a client needs system:manage');
      return;
    }
    const data = new win.FormData(form);
    const name = String(data.get('name') ?? '').trim();
    const redirectUri = String(data.get('redirect_uri') ?? '').trim();
    const invalid = validateOauthClient(name, redirectUri);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call(
      'oauth.client_register',
      { name, redirect_uri: redirectUri },
      { idempotencyKey: `studio-oauth-client-${newRequestId()}` },
    );
    note('oauth.client_register', result, `client ${name} registered`);
    if (result.ok) {
      state = rememberOauthSecret(state, {
        kind: 'client',
        id: result.data?.client_id ?? '',
        secret: result.data?.client_secret ?? '',
      });
      await loadOauthClients();
    }
    paint();
  };

  // The consent page: the console is the resource owner, so it generates the
  // PKCE pair and keeps the verifier for the exchange (ADR-094).
  const oauthConsent = async (form) => {
    if (!caps.canBrowse) {
      flash('FORBIDDEN', 'consent needs memory:read');
      return;
    }
    const data = new win.FormData(form);
    const clientId = String(data.get('client_id') ?? '').trim();
    const redirectUri = String(data.get('redirect_uri') ?? '').trim();
    if (!clientId) {
      flash('INVALID_ARGUMENT', 'the client id is required');
      return;
    }
    const verifier = pkceVerifier();
    const result = await client.call('oauth.authorize', {
      client_id: clientId,
      code_challenge: pkceChallenge(verifier),
      code_challenge_method: 'S256',
      redirect_uri: redirectUri,
    }, { idempotencyKey: `studio-oauth-authorize-${newRequestId()}` });
    note('oauth.authorize', result, `code issued for ${clientId}`);
    if (result.ok) {
      state = setPendingCode(state, {
        clientId,
        challenge: pkceChallenge(verifier),
        verifier,
        code: result.data?.code ?? '',
      });
    }
    paint();
  };

  const oauthToken = async (form) => {
    if (!caps.canReadSystem) {
      flash('FORBIDDEN', 'the exchange needs system:read');
      return;
    }
    const data = new win.FormData(form);
    const clientId = String(data.get('client_id') ?? '').trim();
    const code = String(data.get('code') ?? '').trim();
    const verifier =
      String(data.get('verifier') ?? '').trim() ||
      String(state.oauth?.pendingCode?.verifier ?? '');
    const redirectUri = String(data.get('redirect_uri') ?? '').trim();
    const invalid = validateTokenExchange(clientId, code, verifier, redirectUri);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call('oauth.token', {
      client_id: clientId,
      code,
      code_verifier: verifier,
      redirect_uri: redirectUri,
    }, { idempotencyKey: `studio-oauth-token-${code}` });
    note('oauth.token', result, 'token issued');
    if (result.ok) {
      state = rememberOauthSecret(state, {
        kind: 'token',
        id: result.data?.principal_id ?? '',
        secret: result.data?.access_token ?? '',
      });
      state = setPendingCode(state, null);
    }
    paint();
  };

  const oauthVerify = async (form) => {
    if (!caps.canSeeLogs) {
      flash('FORBIDDEN', 'verifying needs gateway:read');
      return;
    }
    const data = new win.FormData(form);
    const token = String(data.get('token') ?? '').trim();
    const invalid = validateVerifyToken(token);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    const result = await client.call('oauth.verify', { token });
    if (result.ok) {
      note(
        'oauth.verify',
        result,
        `token of ${result.data?.principal_id ?? '?'} (${(result.data?.scopes ?? []).join(', ')})`,
      );
    } else {
      // A token check is a read; an unknown or expired token is the answer,
      // not a fault. Show it as a result, not as an error.
      state = { ...state, phase: 'idle' };
      note('oauth.verify', result, `${result.error?.code ?? 'error'}: ${result.error?.message ?? 'unknown token'}`);
    }
    paint();
  };

  const forgetOauthSecret = () => {
    state = forgetOauthSecretState(state);
    paint();
  };

  // ---- Track C: the chat console (ADR-093) ----

  const chatTurn = async (form) => {
    if (!caps.canBrowse) {
      flash('FORBIDDEN', 'chat needs memory:read');
      return;
    }
    const data = new win.FormData(form);
    const message = String(data.get('message') ?? '');
    const sessionId = String(data.get('session_id') ?? '') || state.selectedSessionId || null;
    const invalid = validateChatMessage(message);
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    state = markChatBusy(state);
    paint();
    // `memory.chat` is `Idempotency::Required` in the registry: the
    // (session, message) key makes a retried identical turn dedupe to the
    // first result, while a different message is a different key.
    const result = await client.call(
      'memory.chat',
      { session_id: sessionId, message },
      { idempotencyKey: chatTurnKey(sessionId, message) },
    );
    note('memory.chat', result, result.ok ? 'turn complete' : 'turn failed');
    state = recordChatTurn(state, result.ok ? result.data : null, result.ok ? null : result.error);
    if (result.ok && sessionId) await openSession(sessionId);
    paint();
  };

  // ---- Track C: the session deep link (item 3) ----

  const shareSession = (sessionId) => {
    const url = new URL(win.location?.href ?? 'http://localhost/studio/');
    url.searchParams.set('session', sessionId);
    const target = url.toString();
    win.navigator?.clipboard?.writeText?.(target)?.catch?.(() => {});
    note('session link', { ok: true }, target);
    paint();
  };

  const onInput = (event) => {
    const target = event.target;
    if (!target || !target.name) return;
    if (target.name === 'shared_dir') {
      // The shared-mode block: derive the team DB path live and prefill the
      // `db_path` field (still editable by hand). No new wire field — the
      // derived value travels as the ordinary `db_path`.
      const form = target.closest('form');
      if (!form) return;
      const dir = target.value.trim();
      const derived = dir ? `${dir.replace(/[\\/]+$/, '')}/ukma-team.sqlite` : '';
      const dbPath = form.querySelector('#settings-profile-db_path');
      const preview = form.querySelector('#settings-profile-derived-path');
      if (dbPath && derived) dbPath.value = derived;
      if (preview) preview.textContent = derived || '<dir>/ukma-team.sqlite';
      return;
    }
    if (target.name === 'summary' || target.name === 'content') {
      state = editDraft(state, { [target.name]: target.value });
      // Enable/disable Save without a full repaint, which would move the caret.
      const dirty = isDirty(state);
      const saveButton = root.querySelector('[data-action="save"]');
      const revertButton = root.querySelector('[data-action="revert"]');
      if (saveButton) saveButton.disabled = !dirty;
      if (revertButton) revertButton.disabled = !dirty;
    }
  };

  // M9-S12-T7: write from the tree.
  const writeFromTree = async (form) => {
    if (!capabilities(state.scopes).canEdit) {
      flash('FORBIDDEN', 'writing needs memory:write');
      return;
    }
    const summary = form.querySelector('[name="summary"]')?.value?.trim() || '';
    const episodeType = form.querySelector('[name="episodeType"]')?.value || '';
    const keyFacts = (form.querySelector('[name="keyFacts"]')?.value || '')
      .split('\n')
      .map((line) => line.trim())
      .filter(Boolean);
    const invalid = validateMemoryEpisode({
      sessionId: config.studioSessionId,
      episodeType,
      summary,
    });
    if (invalid) {
      flash('INVALID_ARGUMENT', invalid);
      return;
    }
    state = { ...state, phase: 'saving' };
    paint();
    // Route through the shared episode helper: it wraps the episode in the
    // `StoreEpisode` `input` and carries an idempotency key (the registry
    // requires one for writes). The `episodeType` select offers only valid
    // `EpisodeType` values, and the `keyFacts` field carries the user's
    // content (one fact per line) into the wire's `key_facts`.
    const prepared = memoryEpisodeInput({
      sessionId: config.studioSessionId,
      agentId: config.agentId,
      episodeType,
      summary,
      keyFacts,
      outcome: 'success',
    });
    const result = await client.call('memory.store_episode', prepared.input, {
      idempotencyKey: prepared.idempotencyKey,
    });
    if (!result.ok) {
      // `flash` paints the error banner — no repaint after it (a second paint
      // with `phase: 'idle'` would wipe the banner and the refusal would look
      // like a silent success).
      flash(result.error.code, result.error.message);
      return;
    }
    state = { ...state, phase: 'idle' };
    await loadHealth();
    await resetAndLoadTree();
    paint();
  };

  const onClick = async (event) => {
    const target = event.target?.closest?.('[data-action]');
    if (!target) return;
    const action = target.dataset.action;
    if (action === 'nav') {
      state = setView(state, target.dataset.view);
      paint();
      // The settings editors prefill from the resolved config: entering the
      // page pulls the read once so they are never blank on arrival.
      await settingsAutoLoad();
      return;
    }
    if (action === 'op-row-add' || action === 'op-row-remove') {
      // A record-row table's Add/remove buttons. The rows live in the DOM
      // only (the panel's form is static; nothing repaints between row edits
      // and Invoke), so the table is edited in place and the indexed field
      // names are renumbered — `buildGenericInput` reads them back into the
      // array on submit.
      const form = target.closest('form');
      const path = target.dataset.path;
      const table = form?.querySelector(`table[data-op-rows="${path}"]`);
      if (!table) return;
      const rows = [...table.querySelectorAll('tbody tr')];
      const clearRow = (row) => {
        row.querySelectorAll('input, textarea').forEach((el) => {
          el.value = '';
        });
        row.querySelectorAll('select').forEach((el) => {
          el.selectedIndex = 0;
        });
      };
      if (action === 'op-row-remove') {
        const row = target.closest('tr');
        if (rows.length > 1) {
          row.remove();
        } else {
          // The table always keeps one row: removing the last one clears it
          // (an all-blank row is dropped when the body is built).
          clearRow(row);
        }
      } else {
        const clone = rows[rows.length - 1].cloneNode(true);
        clearRow(clone);
        rows[rows.length - 1].after(clone);
      }
      [...table.querySelectorAll('tbody tr')].forEach((row, index) => {
        row.dataset.opRow = String(index);
        row.querySelectorAll('[name]').forEach((el) => {
          const parts = el.name.split('.');
          parts[parts.length - 2] = String(index);
          el.name = parts.join('.');
        });
      });
      return;
    }
    if (action === 'nav-toggle') {
      // The sidebar accordion: clicking a group toggle opens its submenu and
      // closes every other group; clicking the open one closes it. A single
      // field makes "at most one submenu open" structural. Clicking a toggle
      // also selects the group — navSelected names the selected *page*, and
      // a group's selection is its first offered page (the same page its
      // toggle used to navigate to), so the highlight moves to the clicked
      // group and stays exclusive.
      const group = target.dataset.group;
      const caps = capabilities(state.scopes);
      const entry = NAV.find((e) => e.id === group);
      const firstPage = entry?.pages
        ?.filter((p) => p.offered(caps))
        .map((p) => p.id)[0];
      state = {
        ...state,
        navOpen: state.navOpen === group ? null : group,
        navSelected: firstPage ?? group,
      };
      paint();
      return;
    }
    if (action === 'dismiss-error') {
      state = { ...state, phase: 'idle', error: null };
      paint();
      return;
    }
    if (action === 'select') {
      await select(target.dataset.id);
    } else if (action === 'save') {
      await save();
    } else if (action === 'revert') {
      state = selectMemory(state, state.selected);
      diff = null;
      paint();
    } else if (action === 'diff') {
      showDiff();
    } else if (action === 'conflict-reload') {
      if (!state.selectedId) return;
      state = resolveConflictByReload(state, await retrieve(state.selectedId));
      diff = null;
      paint();
    } else if (action === 'conflict-keep') {
      if (!state.selectedId) return;
      state = resolveConflictByKeepingDraft(state, await retrieve(state.selectedId));
      paint();
    } else if (action === 'review') {
      await decide(
        target.dataset.extraction,
        target.dataset.proposal,
        target.dataset.accept === 'true',
      );
    } else if (action === 'select-session') {
      await openSession(target.dataset.id);
    } else if (action === 'select-working') {
      const block = (state.assets.workingBlocks.items ?? []).find(
        (item) => item?.reference?.id === target.dataset.id,
      );
      state = selectWorkingBlock(state, block ?? null);
      paint();
    } else if (action === 'select-kanban-board') {
      kanbanSelectBoard(target.dataset.id);
    } else if (action === 'load-more-tree') {
      await loadTreePage(target.dataset.cursor);
    } else if (action === 'reset-tree') {
      await resetAndLoadTree();
    } else if (action === 'memory-load-more') {
      await loadMemoryList(target.dataset.cursor, state.assets.kindFilter);
    } else if (action === 'select-document') {
      await openDocument(target.dataset.id);
    } else if (action === 'select-skill') {
      await openSkill(target.dataset.name);
    } else if (action === 'select-direct-skill') {
      await openDirectSkill(target.dataset.id);
    } else if (action === 'doc-ingest-job') {
      await checkDocIngestJob(target.dataset.id);
    } else if (action === 'select-job') {
      const job = (state.jobs ?? []).find((entry) => entry.job_id === target.dataset.id);
      state = selectJob(state, job ?? null);
      paint();
    } else if (action === 'ns-tree') {
      await namespaceTree();
    } else if (action === 'select-account') {
      await openAccount(target.dataset.id);
    } else if (action === 'logs-next' || action === 'logs-prev') {
      const bounds = logPageBounds(state.logs);
      const offset = action === 'logs-next' ? bounds.next : bounds.prev;
      if (offset === null || offset === undefined) return;
      await loadLogs(state.logs.lastQuery ?? {}, offset);
      paint();
    } else if (action === 'unwatch') {
      await unwatch(target.dataset.id);
    } else if (action === 'forget-key') {
      forgetKey();
    } else if (action === 'revoke-gateway-key') {
      await revokeGatewayKey(target.dataset.id);
    } else if (action === 'forget-gateway-key') {
      forgetGatewayKey();
    } else if (action === 'test-gateway-upstream') {
      await upstreamTest(target.dataset.id);
    } else if (action === 'delete-gateway-upstream') {
      await upstreamDelete(target.dataset.id);
    } else if (action === 'delete-gateway-profile') {
      await profileDelete(target.dataset.id);
    } else if (action === 'revoke-gateway-resource-key') {
      await gwKeyRevoke(target.dataset.id);
    } else if (action === 'forget-gateway-resource-secret') {
      forgetGwSecret();
    } else if (action === 'arm-gateway-purge') {
      armGatewayPurge();
    } else if (action === 'forget-oauth-secret') {
      forgetOauthSecret();
    } else if (action === 'share-session') {
      shareSession(target.dataset.id);
    } else if (action === 'select-group') {
      await aclSelectGroup(target.dataset.id);
    } else if (action === 'delete-group') {
      await aclDeleteGroup(target.dataset.id);
    } else if (action === 'remove-member') {
      await aclRemoveMember(target.dataset.id);
    } else if (action === 'revoke-grant') {
      await aclRevoke(target.dataset.id);
    } else if (action === 'freeze-user' || action === 'unfreeze-user') {
      await freezeUser(
        target.dataset.account,
        target.dataset.user,
        action === 'freeze-user' ? 'freeze' : 'unfreeze',
      );
    }
  };

  const onSubmit = async (event) => {
    const form = event.target?.closest?.('[data-form]');
    if (!form) return;
    if (form.dataset.form === 'tree-write') {
      event.preventDefault();
      await writeFromTree(form);
      return;
    }
    if (form.dataset.form === 'namespace-ns') {
      event.preventDefault();
      await namespaceLs(form);
      return;
    }
    if (form.dataset.form === 'namespace-grep') {
      event.preventDefault();
      await namespaceGrep(form);
      return;
    }
    if (form.dataset.form === 'ns-write') {
      event.preventDefault();
      await namespaceWrite(form);
      return;
    }
    if (form.dataset.form === 'ns-edit') {
      event.preventDefault();
      await namespaceEdit(form);
      return;
    }
    if (form.dataset.form === 'ns-mkdir') {
      event.preventDefault();
      await namespaceMkdir(form);
      return;
    }
    if (form.dataset.form === 'ns-attrs') {
      event.preventDefault();
      await namespaceSetAttrs(form);
      return;
    }
    if (form.dataset.form === 'ns-move') {
      event.preventDefault();
      await namespaceMove(form);
      return;
    }
    if (form.dataset.form === 'ns-copy') {
      event.preventDefault();
      await namespaceCopy(form);
      return;
    }
    if (form.dataset.form === 'ns-remove') {
      event.preventDefault();
      await namespaceRemove(form);
      return;
    }
    if (form.dataset.form === 'job-run') {
      event.preventDefault();
      await jobRun(form);
      return;
    }
    if (form.dataset.form === 'job-cancel') {
      event.preventDefault();
      await jobCancel(form);
      return;
    }
    if (form.dataset.form === 'logs') {
      event.preventDefault();
      const data = new win.FormData(form);
      await loadLogs(
        {
          keyId: String(data.get('key_id') ?? ''),
          outcome: String(data.get('outcome') ?? ''),
          from: String(data.get('from') ?? ''),
          to: String(data.get('to') ?? ''),
        },
        0,
      );
      paint();
      return;
    }
    if (form.dataset.form === 'watch') {
      event.preventDefault();
      await registerWatch(form);
      return;
    }
    if (form.dataset.form === 'compile') {
      event.preventDefault();
      await compile(form);
      return;
    }
    if (form.dataset.form === 'acl-select') {
      event.preventDefault();
      await aclListGroups(form);
      return;
    }
    if (form.dataset.form === 'acl-group') {
      event.preventDefault();
      await aclCreateGroup(form);
      return;
    }
    if (form.dataset.form === 'acl-member') {
      event.preventDefault();
      const data = new win.FormData(form);
      await aclMemberAction(form, String(data.get('action') ?? 'add'));
      return;
    }
    if (form.dataset.form === 'acl-grant') {
      event.preventDefault();
      await aclGrant(form);
      return;
    }
    if (form.dataset.form === 'account-create') {
      event.preventDefault();
      await createAccount(form);
      return;
    }
    if (form.dataset.form === 'user-create') {
      event.preventDefault();
      await createUser(form);
      return;
    }
    if (form.dataset.form === 'key-issue') {
      event.preventDefault();
      await issueKey(form);
      return;
    }
    if (form.dataset.form === 'key-revoke') {
      event.preventDefault();
      await revokeKey(form);
      return;
    }
    if (form.dataset.form === 'gateway-key-issue') {
      event.preventDefault();
      await issueGatewayKey(form);
      return;
    }
    if (form.dataset.form === 'gateway-upstream-create') {
      event.preventDefault();
      await upstreamCreate(form);
      return;
    }
    if (form.dataset.form === 'gateway-upstream-update') {
      event.preventDefault();
      await upstreamUpdate(form);
      return;
    }
    if (form.dataset.form === 'gateway-profile-upsert') {
      event.preventDefault();
      await profileUpsert(form);
      return;
    }
    if (form.dataset.form === 'gateway-resource-key-issue') {
      event.preventDefault();
      await gwKeyIssue(form);
      return;
    }
    if (form.dataset.form === 'gateway-purge') {
      event.preventDefault();
      await gwPurge(form);
      return;
    }
    if (form.dataset.form === 'oauth-client-register') {
      event.preventDefault();
      await registerOauthClient(form);
      return;
    }
    if (form.dataset.form === 'oauth-consent') {
      event.preventDefault();
      await oauthConsent(form);
      return;
    }
    if (form.dataset.form === 'oauth-token') {
      event.preventDefault();
      await oauthToken(form);
      return;
    }
    if (form.dataset.form === 'oauth-verify') {
      event.preventDefault();
      await oauthVerify(form);
      return;
    }
    if (form.dataset.form === 'chat-turn') {
      event.preventDefault();
      await chatTurn(form);
      return;
    }
    if (form.dataset.form === 'memory-kind-filter') {
      event.preventDefault();
      await filterMemoryKinds(form);
      return;
    }
    if (form.dataset.form === 'memory-episode-create') {
      event.preventDefault();
      await storeEpisode(form);
      return;
    }
    if (form.dataset.form === 'memory-fact-create') {
      event.preventDefault();
      await proposeFact(form);
      return;
    }
    if (form.dataset.form === 'memory-validity-set') {
      event.preventDefault();
      await setValidity(form);
      return;
    }
    if (form.dataset.form === 'memory-code-link') {
      event.preventDefault();
      await linkCode(form);
      return;
    }
    if (form.dataset.form === 'memory-code-unlink') {
      event.preventDefault();
      await unlinkCode(form);
      return;
    }
    if (form.dataset.form === 'memory-forget') {
      event.preventDefault();
      await forgetRecord(form);
      return;
    }
    if (form.dataset.form === 'session-open') {
      event.preventDefault();
      const data = new win.FormData(form);
      const sessionId = String(data.get('session_id') ?? '').trim();
      if (!sessionId) {
        flash('INVALID_ARGUMENT', 'session id is required');
        return;
      }
      await openSession(sessionId);
      return;
    }
    if (form.dataset.form === 'session-append') {
      event.preventDefault();
      await sessionAppend(form);
      return;
    }
    if (form.dataset.form === 'session-commit') {
      event.preventDefault();
      await sessionCommit(form);
      return;
    }
    if (form.dataset.form === 'session-delete') {
      event.preventDefault();
      await sessionDelete(form);
      return;
    }
    if (form.dataset.form === 'working-list') {
      event.preventDefault();
      const data = new win.FormData(form);
      await loadWorkingBlocks(
        String(data.get('sessionId') ?? '').trim(),
        String(data.get('agentId') ?? '').trim(),
      );
      return;
    }
    if (form.dataset.form === 'working-put') {
      event.preventDefault();
      await workingPut(form);
      return;
    }
    if (form.dataset.form === 'working-remove') {
      event.preventDefault();
      await workingRemove(form);
      return;
    }
    if (form.dataset.form === 'working-evict') {
      event.preventDefault();
      await workingEvict(form);
      return;
    }
    if (form.dataset.form === 'privacy-get') {
      event.preventDefault();
      await privacyGet(form);
      return;
    }
    if (form.dataset.form === 'privacy-scan') {
      event.preventDefault();
      await privacyScan(form);
      return;
    }
    if (form.dataset.form === 'privacy-upsert') {
      event.preventDefault();
      await privacyUpsert(form);
      return;
    }
    if (form.dataset.form === 'privacy-activate') {
      event.preventDefault();
      await privacyActivate(form);
      return;
    }
    if (form.dataset.form === 'rule-search') {
      event.preventDefault();
      await ruleSearch(form);
      return;
    }
    if (form.dataset.form === 'rule-compile') {
      event.preventDefault();
      await ruleCompile(form);
      return;
    }
    if (form.dataset.form === 'recall-policy-set') {
      event.preventDefault();
      await recallPolicySet(form);
      return;
    }
    if (form.dataset.form === 'procedure-register') {
      event.preventDefault();
      await procedureRegister(form);
      return;
    }
    if (form.dataset.form === 'procedure-review') {
      event.preventDefault();
      await procedureReview(form);
      return;
    }
    if (form.dataset.form === 'procedure-outcome') {
      event.preventDefault();
      await procedureOutcome(form);
      return;
    }
    if (form.dataset.form === 'consolidate') {
      event.preventDefault();
      await consolidate(form);
      return;
    }
    if (form.dataset.form === 'get-consolidation-job') {
      event.preventDefault();
      await getConsolidationJob(form);
      return;
    }
    if (form.dataset.form === 'get-budget') {
      event.preventDefault();
      await getBudget(form);
      return;
    }
    if (form.dataset.form === 'begin-reconsolidation') {
      event.preventDefault();
      await beginReconsolidation(form);
      return;
    }
    if (form.dataset.form === 'commit-reconsolidation') {
      event.preventDefault();
      await commitReconsolidation(form);
      return;
    }
    if (form.dataset.form === 'requirements-list') {
      event.preventDefault();
      await requirementsList(form);
      return;
    }
    if (form.dataset.form === 'requirements-extract') {
      event.preventDefault();
      await requirementsExtract(form);
      return;
    }
    if (form.dataset.form === 'requirement-review') {
      event.preventDefault();
      await requirementReview(form);
      return;
    }
    if (form.dataset.form === 'doc-ingest') {
      event.preventDefault();
      await docIngest(form);
      return;
    }
    if (form.dataset.form === 'doc-reindex') {
      event.preventDefault();
      await docReindex(form);
      return;
    }
    if (form.dataset.form === 'doc-tags') {
      event.preventDefault();
      await docSetTags(form);
      return;
    }
    if (form.dataset.form === 'doc-tags-batch') {
      event.preventDefault();
      await docBatchSetTags(form);
      return;
    }
    if (form.dataset.form === 'doc-attrs') {
      event.preventDefault();
      await docSetAttrs(form);
      return;
    }
    if (form.dataset.form === 'doc-remove') {
      event.preventDefault();
      await docRemove(form);
      return;
    }
    if (form.dataset.form === 'doc-parse-preview') {
      event.preventDefault();
      await docParsePreview(form);
      return;
    }
    if (form.dataset.form === 'doc-search') {
      event.preventDefault();
      await docSearch(form);
      return;
    }
    if (form.dataset.form === 'skill-create') {
      event.preventDefault();
      await skillCreate(form);
      return;
    }
    if (form.dataset.form === 'skill-register') {
      event.preventDefault();
      await skillRegister(form);
      return;
    }
    if (form.dataset.form === 'skill-validate') {
      event.preventDefault();
      await skillValidate(form);
      return;
    }
    if (form.dataset.form === 'skill-audit') {
      event.preventDefault();
      await skillAudit(form);
      return;
    }
    if (form.dataset.form === 'skill-find') {
      event.preventDefault();
      await skillFind(form);
      return;
    }
    if (form.dataset.form === 'template-list') {
      event.preventDefault();
      await templateList(form);
      return;
    }
    if (form.dataset.form === 'template-get') {
      event.preventDefault();
      await templateGet(form);
      return;
    }
    if (form.dataset.form === 'template-publish') {
      event.preventDefault();
      await templatePublish(form);
      return;
    }
    if (form.dataset.form === 'template-delete') {
      event.preventDefault();
      await templateDelete(form);
      return;
    }
    if (form.dataset.form === 'snapshot-log') {
      event.preventDefault();
      await snapshotLog(form);
      return;
    }
    if (form.dataset.form === 'snapshot-versions') {
      event.preventDefault();
      await snapshotVersions(form);
      return;
    }
    if (form.dataset.form === 'snapshot-show') {
      event.preventDefault();
      await snapshotShow(form);
      return;
    }
    if (form.dataset.form === 'snapshot-diff') {
      event.preventDefault();
      await snapshotDiff(form);
      return;
    }
    if (form.dataset.form === 'snapshot-diff-paths') {
      event.preventDefault();
      await snapshotDiffPaths(form);
      return;
    }
    if (form.dataset.form === 'snapshot-commit') {
      event.preventDefault();
      await snapshotCommit(form);
      return;
    }
    if (form.dataset.form === 'snapshot-restore') {
      event.preventDefault();
      await snapshotRestore(form);
      return;
    }
    if (form.dataset.form === 'snapshot-ignore-rules') {
      event.preventDefault();
      await snapshotIgnoreRules(form);
      return;
    }
    if (form.dataset.form === 'kanban-board-list') {
      event.preventDefault();
      await kanbanBoardList(form);
      return;
    }
    if (form.dataset.form === 'kanban-board-create') {
      event.preventDefault();
      await kanbanBoardCreate(form);
      return;
    }
    if (form.dataset.form === 'kanban-card-create') {
      event.preventDefault();
      await kanbanCardCreate(form);
      return;
    }
    if (form.dataset.form === 'kanban-card-get') {
      event.preventDefault();
      await kanbanCardGet(form);
      return;
    }
    if (form.dataset.form === 'kanban-card-transition') {
      event.preventDefault();
      await kanbanCardTransition(form);
      return;
    }
    // Database Intelligence console (DBAPI-01..06) and the models &
    // configuration console.
    if (form.dataset.form === 'db-connections-list') {
      event.preventDefault();
      await dbConnectionsList(form);
      return;
    }
    if (form.dataset.form === 'db-connect') {
      event.preventDefault();
      await dbConnect(form);
      return;
    }
    if (form.dataset.form === 'db-disconnect') {
      event.preventDefault();
      await dbDisconnect(form);
      return;
    }
    if (form.dataset.form === 'db-profile') {
      event.preventDefault();
      await dbProfile(form);
      return;
    }
    if (form.dataset.form === 'db-query') {
      event.preventDefault();
      await dbQuery(form);
      return;
    }
    if (form.dataset.form === 'db-generate') {
      event.preventDefault();
      await dbGenerate(form);
      return;
    }
    if (form.dataset.form === 'settings-capabilities') {
      event.preventDefault();
      await settingsCapabilities();
      return;
    }
    if (form.dataset.form === 'settings-config-set') {
      event.preventDefault();
      await settingsConfigSet(form);
      return;
    }
    if (form.dataset.form === 'settings-config-form-set') {
      event.preventDefault();
      await settingsConfigFormSet(form);
      return;
    }
    if (form.dataset.form === 'settings-config-profile-set') {
      event.preventDefault();
      await settingsProfileSet(form);
      return;
    }
    if (form.dataset.form === 'extraction') {
      // The form is part of the review page (rendered on navigation), so it
      // is handled by the delegation rather than a boot-time binding.
      event.preventDefault();
      const data = new win.FormData(form);
      const id = String(data.get('extraction_id') ?? '').trim();
      if (id) await openExtraction(id);
      return;
    }
    // Generic operation handler for code/trace pages: any form with a
    // `data-op` attribute invokes that operation with the structured input
    // rebuilt from its template.
    const opAttr = form.dataset.op;
    if (opAttr) {
      event.preventDefault();
      await invokeGenericOp(form, opAttr);
      return;
    }
    // Dedicated code symbol find form.
    if (form.dataset.form === 'code-find-symbols') {
      event.preventDefault();
      await codeFindSymbols(form);
      return;
    }
    if (form.dataset.form !== 'search') return;
    event.preventDefault();
    const data = new win.FormData(form);
    await search(String(data.get('q') ?? ''), data.get('plan') === 'on');
  };

  // The runtime-key value form: the JSON field only applies when the type
  // dropdown says "json" — hide whichever field does not (an external module
  // listener, so the strict CSP is untouched). The storage-profile form works
  // the same way: the kind dropdown shows only the matching backend fieldset.
  const onChange = (event) => {
    const target = event.target;
    if (target?.name === 'profile_kind') {
      const form = target.closest('form');
      if (!form) return;
      for (const field of form.querySelectorAll('[data-kind-for]')) {
        // A fieldset may serve several kinds (space-separated); show it only
        // when the selected kind is among them.
        field.hidden = !field.dataset.kindFor.split(/\s+/).includes(target.value);
      }
      return;
    }
    if (target?.name !== 'value_type') return;
    const form = target.closest('form');
    if (!form) return;
    const isJson = target.value === 'json';
    const typed = form.querySelector('#settings-config-value');
    const json = form.querySelector('#settings-config-value-json');
    if (typed) typed.hidden = isJson;
    if (json) json.hidden = !isJson;
  };

  doc.addEventListener('input', onInput);
  doc.addEventListener('click', onClick);
  doc.addEventListener('submit', onSubmit);
  doc.addEventListener('change', onChange);

  await loadHealth();
  await loadSessions();
  // The settings editors prefill from the resolved config: a deep-linked
  // settings page pulls the read once at boot, like entering the page via
  // the nav.
  await settingsAutoLoad();
  // Track C: the connection console, guarded by its own scopes.
  await loadGatewayKeys();
  await loadOauthClients();
  // Track C item 3: a deep-linked session opens at boot. The sessions page
  // is the link's default landing — but an explicit `?view=` deep link wins,
  // or the session parameter would silently swallow it.
  if (config.session && caps.canBrowse) {
    await openSession(config.session);
    if (!config.view) state = setView(state, 'sessions');
  }
  await resetAndLoadTree();
  // S12-A: the domain consoles, each guarded by its own scope.
  await loadDocuments();
  await loadSkills();
  await loadDirectSkills();
  await loadJobs();
  await loadAccounts();
  await loadStorage();
  await loadWatches();
  await loadLogs();
  await loadGatewayResources();
  // Database Intelligence: the boot connection list, guarded by its scope.
  await loadDatabaseConnections();
  // T5.3 (optional): deep-link an asset family. loadConfig reads `asset` + `id`;
  // resolveAssetDeepLink (exported, unit-tested) decides whether to open the
  // named family's record. The list is already loaded above (working blocks are
  // loaded inside their run). Unrecognized families and families the current
  // scopes do not offer are flashed honestly (I-4) rather than ignored.
  const assetLink = resolveAssetDeepLink(config, caps, {
    memory: { gate: caps.canBrowse, run: (id) => select(id) },
    sessions: { gate: caps.canBrowse, run: (id) => openSession(id) },
    documents: { gate: caps.canBrowseDocuments, run: (id) => openDocument(id) },
    skills: { gate: caps.canManageSkills, run: (id) => openSkill(id) },
    jobs: {
      gate: caps.canReadSystem,
      run: (id) => {
        const job = (state.jobs ?? []).find((entry) => entry.job_id === id);
        if (!job) {
          flash('UNKNOWN', `job ${id} is not on the loaded job page`);
          return;
        }
        state = selectJob(state, job);
        paint();
      },
    },
    working: {
      gate: caps.canManageWorking,
      run: async (id) => {
        await loadWorkingBlocks(null, null);
        const block = (state.assets.workingBlocks.items ?? []).find(
          (item) => item?.reference?.id === id,
        );
        if (!block) {
          flash('UNKNOWN', `working block ${id} is not on the loaded page`);
          return;
        }
        state = selectWorkingBlock(state, block);
        paint();
      },
    },
  });
  if (assetLink) {
    if (assetLink.code) {
      flash(assetLink.code, assetLink.message);
    } else {
      await assetLink.run();
      // Land on the page that hosts the opened record (resolveActiveView falls
      // back to the dashboard if the page is not offered to this principal).
      const page = {
        memory: 'browser',
        sessions: 'sessions',
        documents: 'documents',
        skills: 'skills',
        jobs: 'jobs',
        working: 'working',
      }[config.asset];
      if (page) state = setView(state, page);
    }
  }
  paint();

  return {
    get state() {
      return state;
    },
    destroy() {
      doc.removeEventListener('input', onInput);
      doc.removeEventListener('click', onClick);
      doc.removeEventListener('submit', onSubmit);
      doc.removeEventListener('change', onChange);
    },
  };
}
