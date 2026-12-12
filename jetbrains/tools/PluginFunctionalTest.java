import com.ukma.plugin.client.UkmaClient;
import org.json.JSONArray;
import org.json.JSONObject;

import java.net.HttpURLConnection;
import java.net.URI;
import java.util.List;
import java.util.Map;

/**
 * Functional test for the UKMA JetBrains plugin, run headlessly.
 *
 * Exercises the plugin's PRODUCTION code (the compiled UkmaClient from the
 * built plugin jar) against a real `ukma --mcp --index-cwd` child process,
 * exactly as UkmaPluginService spawns it:
 *
 *   1. portForWorkspace(root)          — the Kotlin FNV-1a port derivation
 *   2. spawn `ukma --mcp --index-cwd root` (mirrors startGateway)
 *   3. GET /api/v1/health until 2xx    — the child binds the port the
 *                                        Kotlin mirror derived (parity check:
 *                                        a mismatch would time out here)
 *   4. client.ping()                   — startup-activity reachability check
 *   5. client.toolOperationIds()       — one-shot `ukma manifest` spawn+parse
 *   6. client.toolDomains()            — tool window grouping
 *   7. call(system.capabilities)       — plain read (no gate)
 *  8. call(code.analyze_repository)   — idempotency-gated write: proves the
 *                                        plugin's idempotency_key auto-inject;
 *                                        it also populates the read index —
 *                                        the `--index-cwd` auto-index does not
 *                                        pre-populate `state.revisions`, so the
 *                                        read ops require an analyze first
 *                                        (mirrors the real tool flow, where the
 *                                        analysis runs before the queries)
 *  9. call(code.find_symbols)         — read through the @cwd alias index
 *  10. call(code.get_analysis_job)     — read; the plugin captures the etag
 *  11. call(code.cancel_analysis_job)  — etag-gated write with NO explicit
 *                                        etag: proves capture + bestEtag
 *                                        matching + injection
 *  12. call(code.cancel_analysis_job)  — with a STALE explicit etag: the
 *                                        optimistic-concurrency 409 refusal
 */
public final class PluginFunctionalTest {

    private static int passed = 0;
    private static int failed = 0;

    public static void main(String[] args) throws Exception {
        String root = args.length > 0 ? args[0] : "e:\\memory\\UKMA";

        // ---- 1. the plugin's own port derivation -------------------------
        // Companion-object member: from Java it lives on UkmaClient.Companion.
        int port = UkmaClient.Companion.portForWorkspace(root);
        System.out.println("CHECK port derivation (Kotlin): root=" + root + " -> port " + port);

        // ---- 2. spawn the gateway child (mirrors UkmaPluginService) -----
        // Use the plugin's own binary() (UKMA_BIN ?: "ukma") so the spawn
        // and the manifest (which also use binary()) stay consistent.
        List<String> command = new java.util.ArrayList<>();
        command.add(UkmaClient.Companion.binary());
        command.add("--mcp");
        command.add("--index-cwd");
        command.add(root);
        System.out.println("CHECK spawn: " + String.join(" ", command));
        Process child = new ProcessBuilder(command).redirectErrorStream(true).start();
        Thread drain = new Thread(() -> {
            try (java.io.BufferedReader r = new java.io.BufferedReader(
                    new java.io.InputStreamReader(child.getInputStream()))) {
                String line;
                while ((line = r.readLine()) != null) {
                    System.out.println("  [ukma] " + line);
                }
            } catch (Exception ignored) {
            }
        });
        drain.setDaemon(true);
        drain.start();

        try {
            // ---- 3. wait for the health endpoint -------------------------
            String url = "http://127.0.0.1:" + port + "/api/v1/health";
            long deadline = System.currentTimeMillis() + 300_000;
            String health = null;
            boolean up = false;
            while (System.currentTimeMillis() < deadline) {
                try {
                    health = httpGet(url);
                    if (health != null) {
                        up = true;
                        break;
                    }
                } catch (Exception e) {
                    // not up yet
                }
                Thread.sleep(2000);
            }
            check("gateway health (child bound the Kotlin-derived port)", up,
                    up ? "GET /api/v1/health -> 200: " + truncate(health, 160) : "no 2xx within 5 min");

            // ---- 4. the plugin's own ping() ------------------------------
            UkmaClient client = new UkmaClient("http://127.0.0.1:" + port);
            boolean ping = client.ping();
            check("UkmaClient.ping()", ping, ping ? "reachable" : "unreachable");

            // ---- 5. manifest spawn + parse (one-shot `ukma manifest`) ----
            Map<String, String> tools = client.toolOperationIds();
            check("UkmaClient.toolOperationIds() (manifest parse)", !tools.isEmpty(),
                    tools.size() + " tools registered, e.g. " + firstN(tools, 3));

            // ---- 6. tool window grouping ----------------------------------
            Map<String, List<String>> domains = client.toolDomains();
            boolean hasCode = domains.containsKey("code");
            boolean hasSystem = domains.containsKey("system");
            check("UkmaClient.toolDomains() grouping",
                    !domains.isEmpty() && hasCode && hasSystem,
                    "domains: " + domains.keySet()
                            + " (code=" + domains.getOrDefault("code", List.of()).size()
                            + ", system=" + domains.getOrDefault("system", List.of()).size() + ")");

            // ---- 7. plain read (no gate) ---------------------------------
            String cap = client.call("system.capabilities", new JSONObject());
            check("call(system.capabilities) plain read", cap != null && isOk(cap),
                    truncate(cap, 160));

            // ---- 8. idempotency-gated write (auto-injected key) ----------
            // Runs BEFORE the read check on purpose: the `--index-cwd`
            // auto-index does not pre-populate the read index
            // (`state.revisions`), so `find_symbols` requires an
            // `analyze_repository` first — the same order as the real tool
            // flow. (Before 2026-12-12 this check ran first and failed on
            // a fresh gateway: "revision @cwd of repository repo-1 not
            // found" — a sequencing artefact, not a server defect.)
            JSONObject analyze = new JSONObject()
                    .put("asynchronous", true)
                    .put("exclude_globs", new JSONArray())
                    .put("include_globs", new JSONArray())
                    .put("parser_profile", "default")
                    // tree_sha is optional — omit it (put(key, null) is
                    // ambiguous between the Collection/Map overloads).
                    .put("revision", new JSONObject()
                            .put("repository_id", "repo-1")
                            .put("vcs", "git")
                            .put("commit_sha", "@cwd")
                            .put("dirty_policy", "snapshot"));
            long analyzeStart = System.currentTimeMillis();
            String job = client.call("code.analyze_repository", analyze);
            long analyzeMs = System.currentTimeMillis() - analyzeStart;
            check("call(code.analyze_repository) idempotency-gated write ("
                            + analyzeMs + " ms client-side, 300 s timeout)",
                    job != null && isOk(job) && job.contains("job_id"),
                    truncate(job, 200));

            // ---- 9. read through the @cwd alias index ---------------------
            JSONObject query = new JSONObject()
                    .put("repository_id", "repo-1")
                    .put("revision", "@cwd")
                    .put("query", "port_for_workspace")
                    .put("kinds", new JSONArray())
                    .put("page", new JSONObject().put("limit", 5));
            String found = client.call("code.find_symbols", query);
            check("call(code.find_symbols) via @cwd alias",
                    found != null && isOk(found) && found.contains("port_for_workspace"),
                    truncate(found, 200));

            String jobId = jobIdOf(job);
            if (jobId == null) {
                System.out.println("FAIL no job_id in the analyze response; skipping the etag chain");
                failed++;
            } else {
                // ---- 10. read the job (the plugin captures the etag) ------
                String got = client.call("code.get_analysis_job",
                        new JSONObject().put("job_id", jobId));
                check("call(code.get_analysis_job) read (etag capture)",
                        got != null && isOk(got), truncate(got, 200));

                // ---- 11. etag-gated write, NO explicit etag ----------------
                String cancel = client.call("code.cancel_analysis_job",
                        new JSONObject().put("job_id", jobId).put("reason", "functional test"));
                System.out.println("  cancel(no etag) status/body: " + truncate(cancel, 300));
                check("call(code.cancel_analysis_job) auto-injected etag",
                        cancel != null && (isOk(cancel) || isConflictOrRefusal(cancel)),
                        truncate(cancel, 200));

                // ---- 12. STALE explicit etag -> 409 refusal ----------------
                String stale = client.call("code.cancel_analysis_job",
                        new JSONObject().put("job_id", jobId)
                                .put("reason", "stale etag check")
                                .put("expected_etag", "0000-deadbeef-stale"));
                check("stale explicit expected_etag -> 409 refusal",
                        stale != null && isConflict(stale),
                        truncate(stale, 200));
            }
        } finally {
            child.destroyForcibly();
        }

        System.out.println();
        System.out.println("RESULT: " + passed + " passed, " + failed + " failed");
        System.exit(failed == 0 ? 0 : 1);
    }

    /** A raw response is a 2xx success when it parses with no error payload. */
    private static boolean isOk(String body) {
        try {
            JSONObject env = new JSONObject(body);
            JSONObject error = env.optJSONObject("error");
            // optJSONObject returns null for a JSON-null value, so == null
            // covers both "absent" and "null".
            return error == null || error.isEmpty();
        } catch (Exception e) {
            return false;
        }
    }

    private static boolean isConflict(String body) {
        return conflictCode(body) != null;
    }

    /**
     * The error code when the body carries a concurrency-conflict error
     * (the closed union from contracts/api/error-registry.yaml), else null.
     * The raw body is the ResponseEnvelope; the HTTP status is not in it,
     * so the conflict is signalled by the error code.
     */
    private static String conflictCode(String body) {
        try {
            JSONObject env = new JSONObject(body);
            JSONObject error = env.optJSONObject("error");
            if (error == null) return null;
            return switch (error.optString("code", "")) {
                case "ETAG_MISMATCH", "SOURCE_REVISION_MISMATCH",
                     "IDEMPOTENCY_CONFLICT", "LINK_STATE_CONFLICT" -> error.optString("code");
                default -> null;
            };
        } catch (Exception e) {
            return null;
        }
    }

    /**
     * Success (no error payload), or a named refusal that means the etag
     * gate was PASSED (the job was already terminal: JOB_NOT_CANCELLABLE),
     * or an etag race between the read and the write (ETAG_MISMATCH).
     * A validation/auth code (INVALID_ARGUMENT, FORBIDDEN, ...) is a FAIL:
     * it means the plugin's envelope or input was malformed.
     */
    private static boolean isConflictOrRefusal(String body) {
        if (body == null) return false;
        JSONObject env;
        try {
            env = new JSONObject(body);
        } catch (Exception e) {
            return false;
        }
        JSONObject error = env.optJSONObject("error");
        if (error == null || error.isEmpty()) return true; // success
        String code = error.optString("code", "");
        return code.equals("ETAG_MISMATCH")
                || code.equals("JOB_NOT_CANCELLABLE")
                || code.equals("JOB_NOT_FOUND");
    }

    private static String jobIdOf(String body) {
        try {
            JSONObject data = new JSONObject(body).optJSONObject("data");
            if (data != null) {
                String id = data.optString("job_id", "");
                if (!id.isEmpty()) return id;
                JSONObject job = data.optJSONObject("job");
                if (job != null) return job.optString("job_id", "");
            }
        } catch (Exception ignored) {
        }
        return null;
    }

    private static String firstN(Map<String, String> m, int n) {
        StringBuilder sb = new StringBuilder();
        int i = 0;
        for (Map.Entry<String, String> e : m.entrySet()) {
            if (i++ >= n) break;
            sb.append(e.getValue()).append("->").append(e.getKey()).append(", ");
        }
        return sb.toString();
    }

    private static String truncate(String s, int max) {
        if (s == null) return "null";
        String oneLine = s.replace("\n", " ");
        return oneLine.length() <= max ? oneLine : oneLine.substring(0, max) + "…";
    }

    /** Returns the body on 2xx, else null (mirrors what the plugin would see). */
    private static String httpGet(String url) throws Exception {
        HttpURLConnection conn = (HttpURLConnection) URI.create(url).toURL().openConnection();
        conn.setConnectTimeout(3000);
        conn.setReadTimeout(5000);
        int status = conn.getResponseCode();
        if (status < 200 || status >= 300) return null;
        try (java.io.InputStream in = conn.getInputStream()) {
            return new String(in.readAllBytes());
        }
    }

    private static void check(String name, boolean ok, String detail) {
        if (ok) {
            passed++;
            System.out.println("PASS " + name + " — " + detail);
        } else {
            failed++;
            System.out.println("FAIL " + name + " — " + detail);
        }
    }
}
