// Hand-written SDK core (ADR-085). Not produced by gen_contracts.py —
// that script generates the per-operation `ukma_operations` table from
// contracts/api/operation-registry.yaml; this file supplies the generic
// dispatch it relies on: auth, envelope (de)serialisation, error mapping
// (the closed set in contracts/api/error-registry.yaml, spec §31.3), and
// retries. A single envelope client over the registry-derived operations,
// not a second protocol (ADR-085).
package ukma

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"strings"
)

// APIVersion is the envelope `api_version` this client sends. The gateway
// compares only its major against the operation's declared `api_major`.
const APIVersion = "1.0.0"

// Request is the wire envelope of a UKMA operation call (single protocol;
// no second protocol, ADR-085). It mirrors `RequestEnvelope<T>` in
// crates/ukma-contracts/src/lib.rs, whose `#[serde(deny_unknown_fields)]`
// refuses any other shape with INVALID_SCHEMA — the field names here are the
// contract, not a stylistic choice.
type Request struct {
	APIVersion string          `json:"api_version"`
	Operation  string          `json:"operation"`
	Context    Context         `json:"context"`
	Input      json.RawMessage `json:"input"`
}

// ScopeRef mirrors the wire `ScopeRef`: tenant and project are required, the
// four optional dimensions are omitted when absent.
type ScopeRef struct {
	TenantID    string  `json:"tenant_id"`
	ProjectID   string  `json:"project_id"`
	RepoID      *string `json:"repo_id,omitempty"`
	WorkspaceID *string `json:"workspace_id,omitempty"`
	AgentID     *string `json:"agent_id,omitempty"`
	SessionID   *string `json:"session_id,omitempty"`
}

// Context mirrors the wire `RequestContext`: the caller's identity, the scope
// it is addressing and the per-call options. `consistency` is one of
// `eventual`, `read_your_writes`, `snapshot`, `strict_generation`.
type Context struct {
	RequestID          string   `json:"request_id"`
	TraceID            string   `json:"trace_id"`
	Scope              ScopeRef `json:"scope"`
	PrincipalID        string   `json:"principal_id"`
	Scopes             []string `json:"scopes"`
	DeadlineAt         *string  `json:"deadline_at,omitempty"`
	Consistency        string   `json:"consistency"`
	RequiredGeneration *string  `json:"required_generation,omitempty"`
	SnapshotID         *string  `json:"snapshot_id,omitempty"`
	IdempotencyKey     *string  `json:"idempotency_key,omitempty"`
	ExpectedEtag       *string  `json:"expected_etag,omitempty"`
	DelegationToken    *string  `json:"delegation_token,omitempty"`
}

// Response mirrors the wire `ResponseEnvelope<T>`.
type Response struct {
	APIVersion       string            `json:"api_version"`
	RequestID        string            `json:"request_id"`
	TraceID          string            `json:"trace_id"`
	Status           string            `json:"status"`
	Data             json.RawMessage   `json:"data,omitempty"`
	Error            *ErrorEnvelope    `json:"error,omitempty"`
	Warnings         []string          `json:"warnings,omitempty"`
	PartialReasons   []json.RawMessage `json:"partial_reasons,omitempty"`
	SnapshotID       *string           `json:"snapshot_id,omitempty"`
	IndexGeneration  *string           `json:"index_generation,omitempty"`
	Freshness        string            `json:"freshness,omitempty"`
	ObservedRevision *string           `json:"observed_revision,omitempty"`
}

// ErrorEnvelope is the error on the wire (`ErrorDetail` in the contract); its
// Code is a member of the closed registry set (spec §31.3).
type ErrorEnvelope struct {
	Code         string  `json:"code"`
	SafeMessage  string  `json:"safe_message"`
	Retryable    bool    `json:"retryable"`
	RetryAfterMs *uint64 `json:"retry_after_ms,omitempty"`
}

// The closed error code set (spec §31.3; ADR-035). An unlisted code MUST
// be mapped to Internal — never a local enum value (ADR-085).
const (
	ECInvalidSchema             = "INVALID_SCHEMA"
	ECInvalidArgument           = "INVALID_ARGUMENT"
	ECUnauthenticated           = "UNAUTHENTICATED"
	ECForbidden                 = "FORBIDDEN"
	ECNotFound                  = "NOT_FOUND"
	ECSourceRevisionMismatch    = "SOURCE_REVISION_MISMATCH"
	ECEtagMismatch              = "ETAG_MISMATCH"
	ECIdempotencyConflict       = "IDEMPOTENCY_CONFLICT"
	ECCursorExpired             = "CURSOR_EXPIRED"
	ECCapabilityUnavailable     = "CAPABILITY_UNAVAILABLE"
	ECConsistencyUnsupported    = "CONSISTENCY_UNSUPPORTED"
	ECIndexStale                = "INDEX_STALE"
	ECIndexNotReady             = "INDEX_NOT_READY"
	ECSourceParseFailed         = "SOURCE_PARSE_FAILED"
	ECUnsupportedMediaType      = "UNSUPPORTED_MEDIA_TYPE"
	ECSourceUnavailable         = "SOURCE_UNAVAILABLE"
	ECSourceTooLarge            = "SOURCE_TOO_LARGE"
	ECResourceLimit             = "RESOURCE_LIMIT"
	ECInsufficientContextBudget = "INSUFFICIENT_CONTEXT_BUDGET"
	ECContextBudgetExceeded     = "CONTEXT_BUDGET_EXCEEDED"
	ECConflictingEvidence       = "CONFLICTING_EVIDENCE"
	ECEvidenceRequired          = "EVIDENCE_REQUIRED"
	ECLinkStateConflict         = "LINK_STATE_CONFLICT"
	ECCrossScopeDenied          = "CROSS_SCOPE_DENIED"
	ECDelegationExpired         = "DELEGATION_EXPIRED"
	ECPolicyDenied              = "POLICY_DENIED"
	ECStorageCommitUnknown      = "STORAGE_COMMIT_UNKNOWN"
	ECStorageUnavailable        = "STORAGE_UNAVAILABLE"
	ECIndexProjectionFailed     = "INDEX_PROJECTION_FAILED"
	ECJobNotCancellable         = "JOB_NOT_CANCELLABLE"
	ECJobNotFound               = "JOB_NOT_FOUND"
	ECAlreadyDeleted            = "ALREADY_DELETED"
	ECDeletionBlocked           = "DELETION_BLOCKED"
	ECPrivacyConfigInvalid      = "PRIVACY_CONFIG_INVALID"
	ECEncryptionUnavailable     = "ENCRYPTION_UNAVAILABLE"
	ECModelProfileMismatch      = "MODEL_PROFILE_MISMATCH"
	ECExtractionFailed          = "EXTRACTION_FAILED"
	ECPackFormatUnsupported     = "PACK_FORMAT_UNSUPPORTED"
	ECPackIntegrityFailed       = "PACK_INTEGRITY_FAILED"
	ECModelUnavailable          = "MODEL_UNAVAILABLE"
	ECTimeout                   = "TIMEOUT"
	ECRateLimited               = "RATE_LIMITED"
	ECInternal                  = "INTERNAL"
	ECLiveUnreachable           = "LIVE_UNREACHABLE"
	ECLiveInvokeDenied          = "LIVE_INVOKE_DENIED"
	ECWatchInvalidTarget        = "WATCH_INVALID_TARGET"
	ECNamespacePathRo           = "NAMESPACE_PATH_RO"
	ECLlmUnreachable            = "LLM_UNREACHABLE"
	ECGraphRestoreIncomplete    = "GRAPH_RESTORE_INCOMPLETE"
	ECWriterFenced              = "WRITER_FENCED"
)

// retryableByCode maps each closed code to its retry semantics (spec §15).
var retryableByCode = map[string]bool{
	"INVALID_SCHEMA":              false,
	"INVALID_ARGUMENT":            false,
	"UNAUTHENTICATED":             false,
	"FORBIDDEN":                   false,
	"NOT_FOUND":                   false,
	"SOURCE_REVISION_MISMATCH":    true,
	"ETAG_MISMATCH":               false,
	"IDEMPOTENCY_CONFLICT":        false,
	"CURSOR_EXPIRED":              false,
	"CAPABILITY_UNAVAILABLE":      false,
	"CONSISTENCY_UNSUPPORTED":     false,
	"INDEX_STALE":                 true,
	"INDEX_NOT_READY":             true,
	"SOURCE_PARSE_FAILED":         true,
	"UNSUPPORTED_MEDIA_TYPE":      false,
	"SOURCE_UNAVAILABLE":          true,
	"SOURCE_TOO_LARGE":            false,
	"RESOURCE_LIMIT":              false,
	"INSUFFICIENT_CONTEXT_BUDGET": false,
	"CONTEXT_BUDGET_EXCEEDED":     true,
	"CONFLICTING_EVIDENCE":        true,
	"EVIDENCE_REQUIRED":           false,
	"LINK_STATE_CONFLICT":         false,
	"CROSS_SCOPE_DENIED":          false,
	"DELEGATION_EXPIRED":          false,
	"POLICY_DENIED":               false,
	"STORAGE_COMMIT_UNKNOWN":      true,
	"STORAGE_UNAVAILABLE":         true,
	"INDEX_PROJECTION_FAILED":     true,
	"JOB_NOT_CANCELLABLE":         false,
	"JOB_NOT_FOUND":               false,
	"ALREADY_DELETED":             false,
	"DELETION_BLOCKED":            false,
	"PRIVACY_CONFIG_INVALID":      false,
	"ENCRYPTION_UNAVAILABLE":      false,
	"MODEL_PROFILE_MISMATCH":      false,
	"EXTRACTION_FAILED":           false,
	"PACK_FORMAT_UNSUPPORTED":     false,
	"PACK_INTEGRITY_FAILED":       false,
	"MODEL_UNAVAILABLE":           true,
	"TIMEOUT":                     true,
	"RATE_LIMITED":                true,
	"INTERNAL":                    true,
	"LIVE_UNREACHABLE":            true,
	"LIVE_INVOKE_DENIED":          false,
	"WATCH_INVALID_TARGET":        false,
	"NAMESPACE_PATH_RO":           false,
	"LLM_UNREACHABLE":             true,
	"GRAPH_RESTORE_INCOMPLETE":    false,
	"WRITER_FENCED":               false,
}

// Error is a closed UKMA error surfaced to the caller.
type Error struct {
	Code    string
	Message string
	Op      string
}

func (e *Error) Error() string {
	return fmt.Sprintf("ukma: %s: %s: %s", e.Op, e.Code, e.Message)
}

// Retryable reports the retry semantics of the error's normalized code.
func (e *Error) Retryable() bool { return Retryable(e.Code) }

// NormalizeError maps any wire error code onto the closed set; an unlisted
// code becomes Internal (never a panic, ADR-085).
func NormalizeError(code string) string {
	if _, ok := retryableByCode[code]; ok {
		return code
	}
	return ECInternal
}

// Retryable reports the retry semantics of a normalized error code.
func Retryable(code string) bool { return retryableByCode[NormalizeError(code)] }

// Client is the minimal UKMA HTTP client (ADR-085): one envelope protocol,
// the closed error mapping, no local error enums.
type Client struct {
	BaseURL string
	HTTP    *http.Client
}

// NewClient returns a Client rooted at baseURL (the server's HTTP surface).
func NewClient(baseURL string) *Client {
	return &Client{BaseURL: strings.TrimRight(baseURL, "/"), HTTP: &http.Client{}}
}

// Call performs one operation over the single envelope protocol. The returned
// *Error (when non-nil) is the envelope's error mapped onto the closed set.
//
// The URL is the registry's `server_method` path (`/api/v1/{domain}/{operation}`)
// and the body is the `RequestEnvelope` above — the path and the body's
// `operation` must name the same operation (a mismatch is INVALID_SCHEMA).
func (c *Client) Call(ctx context.Context, op OperationId, requestContext Context, input json.RawMessage) (*Response, error) {
	if input == nil {
		input = json.RawMessage("{}")
	}
	if requestContext.Consistency == "" {
		requestContext.Consistency = "eventual"
	}
	req := Request{
		APIVersion: APIVersion,
		Operation:  string(op),
		Context:    requestContext,
		Input:      input,
	}
	body, err := json.Marshal(req)
	if err != nil {
		return nil, err
	}
	url := c.BaseURL + "/api/v1/" + strings.ReplaceAll(string(op), ".", "/")
	httpReq, err := http.NewRequestWithContext(ctx, http.MethodPost, url, bytes.NewReader(body))
	if err != nil {
		return nil, err
	}
	httpReq.Header.Set("Content-Type", "application/json")
	resp, err := c.HTTP.Do(httpReq)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	var out Response
	if err := json.NewDecoder(resp.Body).Decode(&out); err != nil {
		return nil, err
	}
	if out.Error != nil {
		return &out, &Error{Code: NormalizeError(out.Error.Code), Message: out.Error.SafeMessage, Op: string(op)}
	}
	return &out, nil
}
