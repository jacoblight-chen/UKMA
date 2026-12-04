// Hand-written tests for the generated Go SDK surface (ADR-085).
// The generated files (ukma_operations.go / ukma_client.go) must not be edited
// by hand; these tests pin the invariants the generator must preserve.
package ukma

import (
	"testing"
)

// registryTotal mirrors `counts.total` in contracts/api/operation-registry.yaml
// (the single source). A change here is a deliberate surface change and must
// be paired with the registry + a regeneration.
const registryTotal = 177

func TestOperationCountMatchesRegistry(t *testing.T) {
	if got := len(OPERATIONS); got != registryTotal {
		t.Fatalf("len(OPERATIONS) = %d, want %d (registry counts.total)", got, registryTotal)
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
