/**
 * A minimal gateway client over the same envelope every other surface uses.
 *
 * The extension deliberately does not reuse a bundler: it speaks the published
 * protocol with `fetch`, so a change to the wire shows up here as a failing test
 * rather than a stale generated client.
 */

/** The version this extension speaks. */
export const API_VERSION = "1";

/** Identity and endpoint configuration. */
export interface ClientConfig {
    baseUrl: string;
    tenantId: string;
    projectId: string;
    principalId: string;
    scopes: string[];
    /**
     * Tenant-wide (superuser) memory read (MAPI-31). Opt-in: widens the
     * per-session sandbox to tenant/project so a `None`-scoped reader lists
     * and searches every sandbox in the tenant. Gated on the elevated
     * `memory:tenant_admin` scope, which `clientConfig` adds when this is on.
     * Carried for the memory surfaces; not part of the wire context.
     */
    memoryTenantWide?: boolean;
}

/** A typed failure. `TRANSPORT` means the request never reached the gateway. */
export interface ClientError {
    code: string;
    message: string;
    retryable: boolean;
}

/** The outcome of one call. */
export interface CallResult<T> {
    ok: boolean;
    data: T | null;
    error: ClientError | null;
}

/** Extra envelope preconditions. */
export interface CallOptions {
    idempotencyKey?: string;
    expectedEtag?: string;
}

/** A request envelope. */
export interface Envelope<T> {
    api_version: string;
    operation: string;
    context: Record<string, unknown>;
    input: T;
}

let counter = 0;

/** A stable-enough id without depending on a crypto API. */
export function newId(prefix: string): string {
    counter += 1;
    return `${prefix}-${Date.now().toString(36)}-${counter}`;
}

/** Build a request context. */
export function buildContext(config: ClientConfig, extra: CallOptions = {}): Record<string, unknown> {
    const context: Record<string, unknown> = {
        request_id: newId("req"),
        trace_id: newId("trace"),
        scope: { tenant_id: config.tenantId, project_id: config.projectId },
        principal_id: config.principalId,
        scopes: [...config.scopes],
        consistency: "read_your_writes",
    };
    if (extra.idempotencyKey) {
        context.idempotency_key = extra.idempotencyKey;
    }
    if (extra.expectedEtag) {
        context.expected_etag = extra.expectedEtag;
    }
    return context;
}

/** Build a request envelope. */
export function buildEnvelope<T>(
    operation: string,
    input: T,
    config: ClientConfig,
    extra: CallOptions = {},
): Envelope<T> {
    return {
        api_version: API_VERSION,
        operation,
        context: buildContext(config, extra),
        input,
    };
}

/** Read a response envelope into a typed outcome. */
export function readEnvelope<T>(body: unknown): CallResult<T> {
    if (!body || typeof body !== "object") {
        return {
            ok: false,
            data: null,
            error: { code: "TRANSPORT", message: "no response body", retryable: true },
        };
    }
    const envelope = body as Record<string, any>;
    if (envelope.status === "ok" || envelope.status === "partial") {
        return { ok: true, data: (envelope.data ?? null) as T | null, error: null };
    }
    const detail = envelope.error ?? {};
    return {
        ok: false,
        data: null,
        error: {
            code: typeof detail.code === "string" ? detail.code : "INTERNAL",
            message:
                typeof detail.safe_message === "string" ? detail.safe_message : "operation failed",
            retryable: detail.retryable === true,
        },
    };
}

/** A client bound to one configuration. */
export interface Client {
    call<T>(operation: string, input: unknown, extra?: CallOptions): Promise<CallResult<T>>;
}

/**
 * Create a client over an injectable `fetch`, so tests need no network.
 */
export function createClient(
    config: ClientConfig,
    fetchImpl: typeof fetch = globalThis.fetch,
): Client {
    return {
        async call<T>(operation: string, input: unknown, extra: CallOptions = {}) {
            const envelope = buildEnvelope(operation, input, config, extra);
            // The registry's REST route is `POST /api/v1/{domain}/{operation}`:
            // the dot-form operation id becomes the two-segment path, while
            // the envelope keeps the dot form (the server matches both).
            const path = `/api/v1/${operation.replace(/\./g, "/")}`;
            let response: Response;
            try {
                response = await fetchImpl(`${config.baseUrl}${path}`, {
                    method: "POST",
                    headers: { "content-type": "application/json" },
                    body: JSON.stringify(envelope),
                });
            } catch (error) {
                return {
                    ok: false,
                    data: null,
                    error: {
                        code: "TRANSPORT",
                        // Name the unreachable URL: a bare "fetch failed"
                        // hides which endpoint refused the connection, and
                        // the port is derived per workspace.
                        message: `${
                            error instanceof Error ? error.message : String(error)
                        } — could not reach ${config.baseUrl}${path}`,
                        retryable: true,
                    },
                } as CallResult<T>;
            }
            let body: unknown;
            try {
                body = await response.json();
            } catch {
                return {
                    ok: false,
                    data: null,
                    error: { code: "TRANSPORT", message: "response was not JSON", retryable: true },
                } as CallResult<T>;
            }
            return readEnvelope<T>(body);
        },
    };
}
