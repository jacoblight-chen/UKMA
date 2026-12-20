// Request envelope construction and the HTTP client.
//
// The studio speaks the same envelope as every other surface (ADR-025): an
// `api_version`, an operation id, a context and the operation input. Building it
// in one place is what keeps the browser from inventing a second protocol.

/** Envelope version the studio speaks. */
export const API_VERSION = '1';

/**
 * @typedef {object} StudioContext
 * @property {string} tenantId
 * @property {string} projectId
 * @property {string} principalId
 * @property {string[]} scopes
 * @property {string} [agentId]
 * @property {string} [sessionId]
 */

/**
 * Build a request context.
 *
 * @param {StudioContext} ctx
 * @param {{idempotencyKey?: string, expectedEtag?: string, requestId?: string}} [extra]
 * @returns {object}
 */
export function buildContext(ctx, extra = {}) {
  const context = {
    request_id: extra.requestId ?? newRequestId(),
    trace_id: newRequestId(),
    scope: {
      tenant_id: ctx.tenantId,
      project_id: ctx.projectId,
    },
    principal_id: ctx.principalId,
    scopes: [...(ctx.scopes ?? [])],
    consistency: 'read_your_writes',
  };
  if (ctx.agentId) context.scope.agent_id = ctx.agentId;
  // The episodic/working/procedural kinds are sandbox-scoped
  // (tenant + project + session + agent, `same_sandbox`). A read only sees
  // the studio's own memory when its scope carries the same session/agent the
  // writes used, so the boot scope is injected here (semantic memory is
  // tenant/project-only and is never hidden by this — `visible_to`).
  if (ctx.sessionId) context.scope.session_id = ctx.sessionId;
  if (extra.idempotencyKey) context.idempotency_key = extra.idempotencyKey;
  if (extra.expectedEtag !== undefined && extra.expectedEtag !== null) {
    context.expected_etag = extra.expectedEtag;
  }
  return context;
}

/**
 * Build a request envelope.
 *
 * @param {string} operation
 * @param {object} input
 * @param {StudioContext} ctx
 * @param {{idempotencyKey?: string, expectedEtag?: string}} [extra]
 * @returns {object}
 */
export function buildEnvelope(operation, input, ctx, extra = {}) {
  return {
    api_version: API_VERSION,
    operation,
    context: buildContext(ctx, extra),
    // Preserve `null`: some operations (e.g. `memory.stats`) take `input: null`,
    // and coercing it to `{}` fails the request schema.
    input: input ?? null,
  };
}

/**
 * A random id for a request or trace. `crypto.randomUUID` when the runtime has
 * it, a counter-based fallback otherwise (so a non-browser test still works).
 *
 * @returns {string}
 */
export function newRequestId() {
  if (typeof globalThis.crypto?.randomUUID === 'function') {
    return globalThis.crypto.randomUUID();
  }
  newRequestId.counter = (newRequestId.counter ?? 0) + 1;
  return `req-${Date.now().toString(36)}-${newRequestId.counter}`;
}

/**
 * The error a failed dispatch produced, shaped for the UI.
 *
 * @typedef {object} StudioError
 * @property {string} code
 * @property {string} message
 * @property {boolean} retryable
 */

/**
 * Turn a response envelope into `{ok, data, error}`.
 *
 * A transport failure and a protocol error are different things and must be
 * distinguishable: a network error has no code, so it gets `TRANSPORT`.
 *
 * @param {unknown} response
 * @returns {{ok: boolean, data: unknown, error: StudioError|null}}
 */
export function readEnvelope(response) {
  if (!response || typeof response !== 'object') {
    return {
      ok: false,
      data: null,
      error: { code: 'TRANSPORT', message: 'no response body', retryable: true },
    };
  }
  const envelope = /** @type {Record<string, any>} */ (response);
  if (envelope.status === 'ok' || envelope.status === 'partial') {
    return { ok: true, data: envelope.data ?? null, error: null };
  }
  const detail = envelope.error ?? {};
  return {
    ok: false,
    data: null,
    error: {
      code: typeof detail.code === 'string' ? detail.code : 'INTERNAL',
      message:
        typeof detail.safe_message === 'string' ? detail.safe_message : 'operation failed',
      retryable: detail.retryable === true,
    },
  };
}

/**
 * Create a client over an injectable `fetch` (so tests need no network).
 *
 * @param {object} options
 * @param {string} options.baseUrl
 * @param {StudioContext} options.context
 * @param {typeof fetch} [options.fetchImpl]
 * @returns {{call: (operation: string, input: object, extra?: object) => Promise<{ok: boolean, data: unknown, error: StudioError|null}>}}
 */
export function createClient({ baseUrl, context, fetchImpl }) {
  const doFetch = fetchImpl ?? globalThis.fetch;
  return {
    async call(operation, input, extra = {}) {
      // The registry's REST route is `POST /api/v1/{domain}/{operation}`:
      // the dot-form operation id becomes the two-segment path, while the
      // envelope keeps the dot form (the server matches both).
      const path = `/api/v1/${operation.replace(/\./g, '/')}`;
      const envelope = buildEnvelope(operation, input, context, extra);
      let response;
      try {
        response = await doFetch(`${baseUrl}${path}`, {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify(envelope),
        });
      } catch (error) {
        return {
          ok: false,
          data: null,
          error: {
            code: 'TRANSPORT',
            message: String(error && error.message ? error.message : error),
            retryable: true,
          },
        };
      }
      let body;
      try {
        body = await response.json();
      } catch {
        return {
          ok: false,
          data: null,
          error: { code: 'TRANSPORT', message: 'response was not JSON', retryable: true },
        };
      }
      return readEnvelope(body);
    },
  };
}
