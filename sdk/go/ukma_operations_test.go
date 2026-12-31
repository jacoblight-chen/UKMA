// Hand-written tests for the generated Go SDK surface (ADR-085).
// The generated files (ukma_operations.go / ukma_client.go) must not be edited
// by hand; these tests pin the invariants the generator must preserve.
package ukma

import (
	"encoding/json"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

// TestOperationCountMatchesRegistry compares the generated table to the
// registry-derived tool manifest (not a hardcoded count, which went stale
// at 183 when the registry grew to 324): the table is generated from the
// registry, so it must match the manifest's tool list exactly.
func TestOperationCountMatchesRegistry(t *testing.T) {
	manifestPath, err := filepath.Abs(filepath.Join("..", "..", "contracts", "mcp", "tool-manifest.json"))
	if err != nil {
		t.Fatalf("resolve the manifest path: %v", err)
	}
	data, err := os.ReadFile(manifestPath)
	if err != nil {
		t.Fatalf("read the tool manifest: %v", err)
	}
	var manifest struct {
		Tools []map[string]any `json:"tools"`
	}
	if err := json.Unmarshal(data, &manifest); err != nil {
		t.Fatalf("parse the tool manifest: %v", err)
	}
	if got, want := len(OPERATIONS), len(manifest.Tools); got != want {
		t.Fatalf("len(OPERATIONS) = %d, want %d (tool-manifest tools)", got, want)
	}
}

func TestOperationIDsUniqueAndNonEmpty(t *testing.T) {
	seen := make(map[string]bool, len(OPERATIONS))
	for _, s := range OPERATIONS {
		if s.ID == "" || s.URI == "" || s.MCP == "" {
			t.Fatalf("operation with empty field: %+v", s)
		}
		if len(s.Scopes) == 0 {
			t.Fatalf("operation %q has no required scopes (deny-by-default)", s.ID)
		}
		if seen[string(s.ID)] {
			t.Fatalf("duplicate operation id %q", s.ID)
		}
		seen[string(s.ID)] = true
	}
}

func TestSpecForRoundTrip(t *testing.T) {
	for _, s := range OPERATIONS {
		if got := SpecFor(s.ID); got == nil || got.ID != s.ID {
			t.Fatalf("SpecFor(%q) did not round-trip", s.ID)
		}
	}
	if SpecFor("no.such_op") != nil {
		t.Fatal("SpecFor(no.such_op) != nil, want nil")
	}
}

func TestNormalizeErrorClosedSet(t *testing.T) {
	for code := range retryableByCode {
		if got := NormalizeError(code); got != code {
			t.Fatalf("NormalizeError(%q) = %q, want itself", code, got)
		}
	}
	// An unlisted code degrades to Internal (never a panic, ADR-085).
	if got := NormalizeError("TOTALLY_UNLISTED"); got != ECInternal {
		t.Fatalf("NormalizeError(TOTALLY_UNLISTED) = %q, want %q", got, ECInternal)
	}
}

func TestErrorRetryableSemantics(t *testing.T) {
	// UNAUTHENTICATED is retryable=false in the registry (§15).
	e := &Error{Code: "UNAUTHENTICATED", Op: "code.find_symbols"}
	if e.Retryable() {
		t.Fatal("UNAUTHENTICATED must not be retryable")
	}
	// INTERNAL is retryable=true in the registry.
	if !Retryable(ECInternal) {
		t.Fatal("INTERNAL must be retryable")
	}
}

// TestSourcesAreGofmtClean pins the codegen contract: the committed Go
// sources (the generated table, the hand-written client, and this test)
// must be gofmt-clean, so `gofmt -l .` in sdk/go reports nothing. An
// LF copy is checked, so the assertion is independent of the working
// tree's line endings (a CRLF checkout is a local autocrlf artifact,
// not a formatting defect). Skipped when no gofmt binary is reachable
// (the suite stays runnable on a toolchain-less machine).
func TestSourcesAreGofmtClean(t *testing.T) {
	gofmtPath, err := exec.LookPath("gofmt")
	if err != nil {
		if root := os.Getenv("GOROOT"); root != "" {
			gofmtPath = filepath.Join(root, "bin", "gofmt")
		} else {
			t.Skip("gofmt is not on PATH and GOROOT is unset; run with a Go toolchain")
		}
	}
	for _, name := range []string{"ukma_client.go", "ukma_operations.go", "ukma_operations_test.go"} {
		src, err := os.ReadFile(name)
		if err != nil {
			t.Fatalf("read %s: %v", name, err)
		}
		lf := []byte(strings.ReplaceAll(string(src), "\r\n", "\n"))
		tmp := filepath.Join(t.TempDir(), name)
		if err := os.WriteFile(tmp, lf, 0o644); err != nil {
			t.Fatalf("write the LF copy of %s: %v", name, err)
		}
		out, err := exec.Command(gofmtPath, "-l", tmp).Output()
		if err != nil {
			t.Fatalf("gofmt -l on %s: %v", name, err)
		}
		if listed := strings.TrimSpace(string(out)); listed != "" {
			t.Fatalf("%s is not gofmt-clean", name)
		}
	}
}
// TestRequestEnvelopeMatchesTheContract pins the wire envelope's field names
// against the contract (`RequestEnvelope` in crates/ukma-contracts/src/lib.rs:
// api_version, operation, context, input — `#[serde(deny_unknown_fields)]`,
// so a wrong or extra field is INVALID_SCHEMA on the server).
func TestRequestEnvelopeMatchesTheContract(t *testing.T) {
        req := Request{
                APIVersion: APIVersion,
                Operation:  "memory.search",
                Context: Context{
                        RequestID:   "req-1",
                        TraceID:     "trace-1",
                        Scope:       ScopeRef{TenantID: "tenant-a", ProjectID: "project-b"},
                        PrincipalID: "principal",
                        Scopes:      []string{"memory:read"},
                        Consistency: "read_your_writes",
                },
                Input: json.RawMessage(`{"query":{}}`),
        }
        data, err := json.Marshal(req)
        if err != nil {
                t.Fatalf("marshal the envelope: %v", err)
        }
        var decoded map[string]json.RawMessage
        if err := json.Unmarshal(data, &decoded); err != nil {
                t.Fatalf("decode the envelope: %v", err)
        }
        for _, key := range []string{"api_version", "operation", "context", "input"} {
                if _, ok := decoded[key]; !ok {
                        t.Fatalf("the envelope is missing contract field %q: %s", key, data)
                }
        }
        if len(decoded) != 4 {
                t.Fatalf("the envelope carries %d fields, the contract declares 4: %s", len(decoded), data)
        }
        // The old flat shape must be gone: those names are refused by the
        // contract (deny_unknown_fields) — the server answers INVALID_SCHEMA.
        for _, stale := range []string{"api_major", "operation_id", "idempotency_key"} {
                if _, ok := decoded[stale]; ok {
                        t.Fatalf("the old flat field %q is still on the wire: %s", stale, data)
                }
        }
        var context map[string]json.RawMessage
        if err := json.Unmarshal(decoded["context"], &context); err != nil {
                t.Fatalf("decode the context: %v", err)
        }
        for _, key := range []string{"request_id", "trace_id", "scope", "principal_id", "scopes", "consistency"} {
                if _, ok := context[key]; !ok {
                        t.Fatalf("the context is missing contract field %q: %s", key, decoded["context"])
                }
        }
        var scope map[string]json.RawMessage
        if err := json.Unmarshal(context["scope"], &scope); err != nil {
                t.Fatalf("decode the scope: %v", err)
        }
        if _, ok := scope["tenant_id"]; !ok {
                t.Fatalf("the scope is missing tenant_id: %s", context["scope"])
        }
        if _, ok := scope["project_id"]; !ok {
                t.Fatalf("the scope is missing project_id: %s", context["scope"])
        }
}

// TestResponseEnvelopeDecodesTheContractShape pins the response the client
// reads: `ResponseEnvelope` (`api_version`, `request_id`, `trace_id`, `status`,
// `data`, `error`, `warnings`, `freshness`) and `ErrorDetail`
// (`code`, `safe_message`, `retryable`).
func TestResponseEnvelopeDecodesTheContractShape(t *testing.T) {
        okWire := `{"api_version":"1.0.0","request_id":"r1","trace_id":"t1","status":"ok","data":{"x":1},"error":null,"warnings":[],"partial_reasons":[],"snapshot_id":null,"index_generation":null,"freshness":"current","observed_revision":null}`
        var ok Response
        if err := json.Unmarshal([]byte(okWire), &ok); err != nil {
                t.Fatalf("decode the ok envelope: %v", err)
        }
        if ok.Status != "ok" {
                t.Fatalf("status = %q, want ok", ok.Status)
        }
        if ok.RequestID != "r1" || ok.TraceID != "t1" {
                t.Fatalf("the ids did not decode: %+v", ok)
        }
        if len(ok.Data) == 0 {
                t.Fatalf("the data did not decode: %+v", ok)
        }
        if ok.Error != nil {
                t.Fatalf("an ok envelope carries no error: %+v", ok.Error)
        }

        errorWire := `{"api_version":"1.0.0","request_id":"r2","trace_id":"t2","status":"error","data":null,"error":{"code":"FORBIDDEN","safe_message":"missing scope memory:write","retryable":false,"retry_after_ms":null},"warnings":[],"partial_reasons":[],"freshness":"unknown"}`
        var failure Response
        if err := json.Unmarshal([]byte(errorWire), &failure); err != nil {
                t.Fatalf("decode the error envelope: %v", err)
        }
        if failure.Error == nil {
                t.Fatal("the error did not decode")
        }
        if got := NormalizeError(failure.Error.Code); got != ECForbidden {
                t.Fatalf("NormalizeError(%q) = %q, want %q", failure.Error.Code, got, ECForbidden)
        }
        if failure.Error.SafeMessage != "missing scope memory:write" {
                t.Fatalf("safe_message = %q", failure.Error.SafeMessage)
        }
        if failure.Error.Retryable {
                t.Fatal("FORBIDDEN must not be retryable")
        }
}