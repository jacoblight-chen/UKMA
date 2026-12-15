// A local, scripted mock of an OpenAI-compatible chat endpoint, used ONLY to
// verify that `ukma-memory-eval --judge` wires end to end (S11-S01 / S11-S07):
// the judge arm must reach the endpoint through the composition runtime, send
// the documented prompt shape, and parse the numeric reply.
//
// The "score" is a mechanical token-overlap heuristic computed from the
// request — it is a mock artefact, never a benchmark result. Reports produced
// against this server must carry this disclosure (the run command names the
// file). Real judge runs point UKMA_LLM_BASE_URL at a real provider.
//
// Usage: node mock-judge.mjs [port]   (default 18234)

import { createServer } from "node:http";

const port = Number(process.argv[2] ?? 18234);

function scoreFromPrompt(userText) {
    // The judge prompt is: Question: … Gold answer: … Retrieved context: …
    const gold = /Gold answer:\s*(.*)/s.exec(userText)?.[1] ?? "";
    const context = /Retrieved context:\s*(.*)$/s.exec(userText)?.[1] ?? "";
    const goldTokens = gold
        .toLowerCase()
        .split(/\W+/)
        .filter((token) => token.length > 2);
    if (goldTokens.length === 0) return 0;
    const haystack = context.toLowerCase();
    const hit = goldTokens.filter((token) => haystack.includes(token)).length;
    // A clean 0..1 score with two decimals: the fraction of gold tokens that
    // the retrieved context actually contains.
    return Number((hit / goldTokens.length).toFixed(2));
}

const server = createServer((request, response) => {
    if (request.method !== "POST" || !request.url.endsWith("/chat/completions")) {
        response.writeHead(404, { "content-type": "application/json" });
        response.end(JSON.stringify({ error: { message: "not found" } }));
        return;
    }
    let body = "";
    request.on("data", (chunk) => (body += chunk));
    request.on("end", () => {
        let parsed;
        try {
            parsed = JSON.parse(body);
        } catch {
            response.writeHead(400, { "content-type": "application/json" });
            response.end(JSON.stringify({ error: { message: "bad json" } }));
            return;
        }
        const userText =
            parsed.messages?.find((message) => message.role === "user")?.content ?? "";
        const score = scoreFromPrompt(userText);
        response.writeHead(200, { "content-type": "application/json" });
        response.end(
            JSON.stringify({
                id: "mock-judge",
                object: "chat.completion",
                model: parsed.model ?? "mock-judge",
                choices: [
                    {
                        index: 0,
                        message: { role: "assistant", content: String(score) },
                        finish_reason: "stop",
                    },
                ],
                usage: { prompt_tokens: 0, completion_tokens: 0 },
            }),
        );
    });
});

server.listen(port, "127.0.0.1", () => {
    console.log(`mock judge listening on http://127.0.0.1:${port}`);
});