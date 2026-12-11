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

    /** The envelope context (the dev-mode identity). */
    private val tenantId = System.getenv("UKMA_TENANT_ID") ?: "default"
    private val projectId = System.getenv("UKMA_PROJECT_ID") ?: "default"
    private val principalId = System.getenv("UKMA_PRINCIPAL_ID") ?: "intellij"
    private val scopes: List<String> =
        (System.getenv("UKMA_SCOPES")
            ?: "memory:read,code:read,code:index,document:read,system:read,traceability:read")
            .split(',')
            .map { it.trim() }
            .filter { it.isNotEmpty() }

    /**
     * Cached manifest tool list (see [toolOperationIds]). Volatile: the
     * tool-window refresh thread and other callers read it outside the
     * `synchronized` block, so the write needs cross-thread visibility.
     */
    @Volatile
    private var manifestCache: Map<String, String>? = null

    /** Whether the gateway is reachable (GET /api/v1/health). */
    fun ping(): Boolean {
        val (status, _) = request("GET", "/api/v1/health", null) ?: return false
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
        manifestCache?.let { return it }
        return synchronized(this) {
            manifestCache ?: fetchManifest()?.also { manifestCache = it } ?: emptyMap()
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
    private fun fetchManifest(): Map<String, String>? {
        val output = runManifest() ?: return null
        return runCatching {
            val tools = JSONObject(output).optJSONArray("tools") ?: return null
            (0 until tools.length()).mapNotNull { i ->
                val tool = tools.getJSONObject(i)
                val name = tool.optString("name")
                val operationId = tool.optString("operation_id")
                if (name.isNotEmpty() && operationId.isNotEmpty()) name to operationId else null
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
     * is present).
     */
    fun call(operation: String, args: JSONObject): String? {
        val id = "intellij-" + System.nanoTime()
        val envelope = JSONObject()
            .put("api_version", "1")
            .put("operation", operation)
            .put(
                "context",
                JSONObject()
                    .put("request_id", id)
                    .put("trace_id", id)
                    .put("scope", JSONObject().put("tenant_id", tenantId).put("project_id", projectId))
                    .put("principal_id", principalId)
                    .put("scopes", JSONArray().put(scopes))
                    .put("consistency", "read_your_writes"),
            )
            .put("input", args)
        // The registry's REST route is `POST /api/v1/{domain}/{operation}`:
        // the dot-form operation id becomes the two-segment path, while the
        // envelope keeps the dot form (the server matches both).
        val path = "/api/v1/" + operation.replace(".", "/")
        val (_, body) = request("POST", path, envelope.toString()) ?: return null
        return body
    }

    /** Spawn a one-shot `ukma manifest` and return its JSON output. */
    private fun runManifest(): String? =
        runCatching {
            val process = ProcessBuilder(binary(), "manifest").start()
            val output = process.inputStream.readBytes().decodeToString()
            process.waitFor(20, TimeUnit.SECONDS)
            if (process.exitValue() == 0) output else null
        }.getOrNull()

    /** Send a request; returns (status, body) or null on transport failure. */
    private fun request(method: String, path: String, body: String?): Pair<Int, String>? =
        runCatching {
            val builder = HttpRequest.newBuilder(URI.create(baseUrl + path))
                .timeout(Duration.ofSeconds(15))
                .header("Content-Type", "application/json")
                .method(
                    method,
                    if (body != null) HttpRequest.BodyPublishers.ofString(body)
                    else HttpRequest.BodyPublishers.noBody()
                )
            val response = http.send(builder.build(), HttpResponse.BodyHandlers.ofString())
            response.statusCode() to response.body()
        }.getOrNull()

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
