package com.ukma.plugin.client

import org.json.JSONArray
import org.json.JSONObject
import java.net.URI
import kotlin.jvm.Volatile
import java.net.http.HttpClient
import java.net.http.HttpRequest
import java.net.http.HttpResponse
import java.time.Duration
import java.util.concurrent.TimeUnit

/**
 * A thin REST client over the UKMA gateway.
 *
 * By default it targets the gateway *embedded* in the `ukma --mcp` child
 * process the plugin spawns (see `UkmaPluginService`): the child derives
 * its HTTP port from the workspace path via `ukma_mcp::port_for_workspace`
 * (FNV-1a 32-bit, `20000 + hash % 10000`), so no separate `ukma-server`
 * process is required. An explicit `baseUrl` — or the `UKMA_BASE_URL`
 * environment variable — takes precedence, e.g. to point at a long-lived
 * `ukma daemon` instead.
 *
 * The tool list comes from a one-shot `ukma manifest` process (the same
 * registry source the server uses), `ping()` talks to
 * `GET /api/v1/health`, and `call()` POSTs the standard `RequestEnvelope`
 * to the registry's REST route `POST /api/v1/{domain}/{operation}`. In
 * dev mode (no API key) the envelope's context is the identity.
 */
class UkmaClient(val baseUrl: String) {
    private val http = HttpClient.newBuilder()
        .connectTimeout(Duration.ofSeconds(5))
        .build()

    /** The default request timeout: fast-fail for the read operations. */
    private val defaultTimeout = Duration.ofSeconds(15)

    /**
     * Operations that build or index on the server side. The reference
     * in-process deployment runs them synchronously even with
     * `asynchronous: true` (`code.analyze_repository` took ~48 s on a
     * 13k-file workspace), so the client timeout must cover the build
     * or the plugin reports a failure the server does not know about.
     * Every other operation stays fast-failing at [defaultTimeout].
     */
    private val slowOperations: Set<String> = setOf("code.analyze_repository")

    private fun timeoutFor(operation: String): Duration =
        if (operation in slowOperations) Duration.ofSeconds(300) else defaultTimeout

    /**
     * The kind of the last transport failure, set by [request] so
     * [call] can name it instead of lumping every failure into
     * "no response". A timeout is explicitly *not* an unreachable
     * gateway: for [slowOperations] the work may still be running
     * server-side.
     */
    @Volatile
    private var transportFailure: String? = null

    /** The envelope context (the dev-mode identity). */
    private val tenantId = System.getenv("UKMA_TENANT_ID") ?: "default"
    private val projectId = System.getenv("UKMA_PROJECT_ID") ?: "default"
    private val principalId = System.getenv("UKMA_PRINCIPAL_ID") ?: "intellij"
    private val scopes: List<String> =
        (System.getenv("UKMA_SCOPES")
            // Scope names are the registry's (`trace:read`, not the domain's
            // `traceability:read`); a scope the registry never declares would
            // be a silent FORBIDDEN on every traceability call.
            ?: "memory:read,code:read,code:index,document:read,system:read,trace:read")
            .split(',')
            .map { it.trim() }
            .filter { it.isNotEmpty() }

    /**
     * Per-tool manifest metadata: the registry's `operation id` plus the
     * envelope requirements the gateway enforces for that operation —
     * `idempotency_key` (`Idempotency::Required` ops reject a context
     * without it) and `expected_etag`. Both flags come straight from the
     * `ukma manifest` output, i.e. the same registry source as the server.
     */
    private class ToolInfo(
        val name: String,
        val operationId: String,
        val idempotencyKeyRequired: Boolean,
        val expectedEtagRequired: Boolean,
    )

    /**
     * Cached manifest (operation id -> [ToolInfo]), see [toolOperationIds].
     * Volatile: the tool-window refresh thread and other callers read it
     * outside the `synchronized` block, so the write needs cross-thread
     * visibility.
     */
    @Volatile
    private var manifestCache: Map<String, ToolInfo>? = null

    /**
     * ETags observed in successful responses (resource ref -> etag, plus
     * the most recent one), captured for the 28 `expected_etag`-gated
     * tools (the cancel / invalidate / review / revision-mutation
     * operations). The gateway accepts the etag inline in the input (or
     * in the context); the handlers validate the value, so a stale
     * capture yields a 409 Conflict — a safe, informative failure
     * (optimistic concurrency, never corruption).
     */
    private val etagByRef = java.util.concurrent.ConcurrentHashMap<String, String>()

    @Volatile
    private var lastEtag: String? = null

    /**
     * The scopes as a FLAT JSON string array. `JSONArray().put(list)` would
     * nest the whole list as a single element (org.json's `put(Object)`
     * has no collection-spreading overload), which the gateway rejects with
     * `invalid type: sequence, expected a string` — every call would 400.
     */
    private fun scopesArray(): JSONArray {
        val array = JSONArray()
        for (scope in scopes) array.put(scope)
        return array
    }

    /** Whether the gateway is reachable (GET /api/v1/health). */
    fun ping(): Boolean {
        val (status, _) = request("GET", "/api/v1/health", null, defaultTimeout) ?: return false
        return status in 200..299
    }

    /**
     * The `name -> operation id` pairs for every registered tool, from a
     * one-shot `ukma manifest` process — the same registry source as the
     * server, so the list does not depend on the HTTP process being up.
     * The tool name (`ukma_code_find_symbols_v1`) is what `ukma --mcp`
     * exposes over stdio; the operation id (`code.find_symbols`) is what
     * the REST route and the envelope name.
     *
     * The manifest is static per binary, so a successful fetch is cached
     * for the client's lifetime: each tool-window refresh used to spawn
     * two `ukma manifest` processes (once via [toolDomains], once via
     * this direct call) — now at most one, on the first lookup. A failed
     * spawn is deliberately NOT cached, so the next lookup retries instead
     * of pinning an empty list.
     */
    fun toolOperationIds(): Map<String, String> {
        manifestCache?.let { return it.entries.associate { (opId, info) -> info.name to opId } }
        return synchronized(this) {
            val cache = manifestCache ?: fetchManifest()?.also { manifestCache = it } ?: emptyMap()
            cache.entries.associate { (opId, info) -> info.name to opId }
        }
    }

    /** Drop the cached manifest so the next lookup re-spawns `ukma manifest`. */
    fun invalidateManifest() {
        manifestCache = null
    }

    /**
     * Spawn a one-shot `ukma manifest` and parse its JSON output.
     * Returns null when the spawn failed or the output did not parse,
     * so callers can choose not to cache the failure.
     */
    private fun fetchManifest(): Map<String, ToolInfo>? {
        val output = runManifest() ?: return null
        return runCatching {
            val tools = JSONObject(output).optJSONArray("tools") ?: return null
            (0 until tools.length()).mapNotNull { i ->
                val tool = tools.getJSONObject(i)
                val name = tool.optString("name")
                val operationId = tool.optString("operation_id")
                if (name.isNotEmpty() && operationId.isNotEmpty()) {
                    operationId to ToolInfo(
                        name = name,
                        operationId = operationId,
                        idempotencyKeyRequired = tool.optBoolean("idempotency_key_required", false),
                        expectedEtagRequired = tool.optBoolean("expected_etag_required", false),
                    )
                } else null
            }.toMap()
        }.getOrNull()
    }

    /** The registered tool names, in manifest order. */
    fun toolNames(): List<String> = toolOperationIds().keys.toList()

    /**
     * Group the registered tool names by domain. A tool is named
     * `ukma_<domain>_<...>_<version>`; the domain is the first segment after
     * `ukma_` (e.g. `code`, `system`, `memory`). Tools that do not follow
     * the convention fall into `other`.
     */
    fun toolDomains(): Map<String, List<String>> {
        val byDomain = linkedMapOf<String, MutableList<String>>()
        for (name in toolNames()) {
            val domain = name.removePrefix("ukma_").substringBefore('_').ifEmpty { "other" }
            byDomain.getOrPut(domain) { mutableListOf() }.add(name)
        }
        return byDomain
    }

    /**
     * The pretty-printed form of a JSON body, or the raw text when it is not
     * valid JSON. Used to render call results in the tool window pane.
     */
    fun pretty(body: String): String =
        runCatching { JSONObject(body).toString(2) }.getOrDefault(body)

    /**
     * Call one registered operation (by operation id, e.g.
     * `code.find_symbols`) with a JSON argument object; the raw response
     * body (a `ResponseEnvelope`, including its `error` payload when one
     * is present). On a transport failure the returned text names the
     * kind (a timeout is distinct from an unreachable gateway: for
     * [slowOperations] the work may still be running server-side).
     */
    fun call(operation: String, args: JSONObject): String? {
        val id = "intellij-" + System.nanoTime()
        val context = JSONObject()
            .put("request_id", id)
            .put("trace_id", id)
            .put("scope", JSONObject().put("tenant_id", tenantId).put("project_id", projectId))
            .put("principal_id", principalId)
            .put("scopes", scopesArray())
            .put("consistency", "read_your_writes")
        if (manifestCache?.get(operation)?.idempotencyKeyRequired == true) {
            // The gateway (Idempotency::Required — 100 of the 244 registered
            // tools in 0.2.0, e.g. code.analyze_repository, which gates the
            // code queries) rejects a context without `idempotency_key`. The
            // MCP/stdio transport auto-injects that key (ukma --mcp); the
            // REST path — this plugin — must supply it itself. The manifest
            // flags per tool which operations require it, so we attach a
            // unique key only there.
            context.put("idempotency_key", "intellij-${System.nanoTime()}-$operation")
        }
        val info = manifestCache?.get(operation)
        val input = if (info?.expectedEtagRequired == true && !args.has("expected_etag")) {
            // Optimistic-concurrency gate (the 28 `expected_etag`-required
            // tools): the etag must come from a read of the target
            // resource. If the user supplied one in the arguments, pass it
            // through; otherwise inject the best captured etag (see
            // [bestEtag]). A stale value yields a 409 Conflict from the
            // server — safe (optimistic concurrency), and it tells the user
            // to re-read the resource.
            val candidate = bestEtag(args)
            if (candidate != null) {
                // JSONObject.clone() is not visible from Kotlin — build the
                // copy entry by entry so the caller's object is untouched.
                val copy = JSONObject()
                for (k in args.keys()) copy.put(k, args[k])
                copy.put("expected_etag", candidate)
                copy
            } else args
        } else args
        val envelope = JSONObject()
            .put("api_version", "1")
            .put("operation", operation)
            .put("context", context)
            .put("input", input)
        // The registry's REST route is `POST /api/v1/{domain}/{operation}`:
        // the dot-form operation id becomes the two-segment path, while the
        // envelope keeps the dot form (the server matches both).
        val path = "/api/v1/" + operation.replace(".", "/")
        val (status, body) =
            request("POST", path, envelope.toString(), timeoutFor(operation))
                ?: return "no response from the gateway: ${transportFailure ?: "transport failure"}"
        if (status in 200..299) captureEtags(runCatching { JSONObject(body) }.getOrNull()?.optJSONObject("data"))
        return body
    }

    /**
     * The best etag to inject into an `expected_etag`-gated call: a
     * captured etag whose resource ref matches an identifier in the
     * arguments (e.g. the `job_id` in the input), else the most recently
     * observed one. A mismatched etag is rejected by the server with a
     * 409 Conflict — optimistic concurrency, so the injection is safe.
     */
    private fun bestEtag(args: JSONObject): String? {
        val keys = args.keys()
        while (keys.hasNext()) {
            val key = keys.next()
            if (key.endsWith("id") || key.endsWith("_id") || key.endsWith("ref")) {
                val value = args.optString(key, "")
                if (value.isNotEmpty()) {
                    etagByRef.entries.firstOrNull { (ref, _) -> ref.contains(value) }?.let { return it.value }
                }
            }
        }
        return lastEtag
    }

    /**
     * Record etags from a successful response's `data` (ref/etag pairs in
     * `data` itself, one level of nested objects, and `data.items[]`) so
     * a later `expected_etag`-gated call can pick one up.
     */
    private fun captureEtags(data: JSONObject?) {
        if (data == null) return
        fun visit(node: JSONObject) {
            val etag = node.optString("etag", "")
            if (etag.isEmpty()) return
            lastEtag = etag
            val ref = node.optString("ref", "")
            if (ref.isNotEmpty()) etagByRef[ref] = etag
        }
        visit(data)
        val keys = data.keys()
        while (keys.hasNext()) {
            val nested = data.optJSONObject(keys.next())
            if (nested != null) visit(nested)
        }
        val items = data.optJSONArray("items")
        if (items != null) {
            for (i in 0 until items.length()) {
                val item = items.optJSONObject(i)
                if (item != null) visit(item)
            }
        }
    }

    /** Spawn a one-shot `ukma manifest` and return its JSON output. */
    private fun runManifest(): String? =
        runCatching {
            val process = ProcessBuilder(binary(), "manifest").start()
            val output = process.inputStream.readBytes().decodeToString()
            process.waitFor(20, TimeUnit.SECONDS)
            if (process.exitValue() == 0) output else null
        }.getOrNull()

    /**
     * Send a request with the given timeout; returns (status, body) or
     * null on transport failure. A failure records its kind in
     * [transportFailure] (a timeout is not an unreachable gateway: the
     * operation may still be running server-side).
     */
    private fun request(
        method: String,
        path: String,
        body: String?,
        timeout: Duration,
    ): Pair<Int, String>? {
        val result = runCatching {
            val builder = HttpRequest.newBuilder(URI.create(baseUrl + path))
                .timeout(timeout)
                .header("Content-Type", "application/json")
                .method(
                    method,
                    if (body != null) HttpRequest.BodyPublishers.ofString(body)
                    else HttpRequest.BodyPublishers.noBody()
                )
            val response = http.send(builder.build(), HttpResponse.BodyHandlers.ofString())
            response.statusCode() to response.body()
        }
        return result.fold(
            onSuccess = {
                transportFailure = null
                it
            },
            onFailure = { failure ->
                transportFailure =
                    if (failure is java.net.http.HttpTimeoutException) {
                        "request timed out after ${timeout.seconds}s (for slow operations the work may still be running server-side; check the job with code.get_analysis_job)"
                    } else "gateway unreachable (${failure.message})"
                null
            },
        )
    }

    companion object {
        /**
         * The default client for a workspace: the embedded gateway at
         * `http://127.0.0.1:<port>`, where the port is
         * `ukma_mcp::port_for_workspace` over the workspace root.
         */
        fun forWorkspace(root: String?): UkmaClient {
            val path = root ?: "."
            val explicit = System.getenv("UKMA_BASE_URL")
            return UkmaClient(explicit ?: "http://127.0.0.1:${portForWorkspace(path)}")
        }

        /**
         * The Kotlin mirror of `ukma_mcp::port_for_workspace` (FNV-1a 32-bit):
         * `port = 20000 + hash % 10000` — the same derivation as the VS Code
         * extension and the `ukma --mcp` child process.
         */
        fun portForWorkspace(path: String): Int {
            var hash = 2166136261u
            for (byte in path.encodeToByteArray()) {
                hash = (hash xor ((byte.toLong() and 0xFF).toUInt())) * 16777619u
            }
            return 20000 + (hash % 10000u).toInt()
        }

        /** The `ukma` binary: the `UKMA_BIN` environment variable, or `ukma` on PATH. */
        fun binary(): String = System.getenv("UKMA_BIN") ?: "ukma"
    }
}
