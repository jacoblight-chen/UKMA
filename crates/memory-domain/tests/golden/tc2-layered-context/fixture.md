# TC2-layered-context golden fixture (tripstream C1, ADR-090)

This fixture pins the layered-context derivation the gate checks.

## memory.layers

Input record (episodic, revision 1):
  summary: "The order was shipped on Monday after the carrier picked it up. The tracking number was sent to the customer and the warehouse confirmed the handoff."

Expected (level = None — all three layers):
  L0 abstract_line: one line, at most 200 chars, cut at a word boundary,
     derived from the sidecar (ADR-067), e.g.
     "The order was shipped on Monday after the carrier picked it up. The"
  L1 overview: at most 1000 chars, cut at a word boundary, the sidecar
     overview (abstract line + key facts, "; "-joined).
  L2 content: the record body verbatim.
  freshness: the sidecar freshness block (total_entries, sampled_entries,
     pending_child_changes).

Expected (level = abstract — only L0):
  abstract_line present; overview and content withheld (null).

Expected (level = detail — only L2):
  content present; abstract_line and overview withheld (null); no
  freshness block (the sidecar is not part of L2).

Error paths:
  a missing record -> NOT_FOUND
  a foreign tenant -> CROSS_SCOPE_DENIED
  no memory:read scope -> FORBIDDEN

## document.layers

Input document (markdown/1, ingested): a document whose first heading is
"Overview" followed by successive paragraphs.

Expected (level = None — all three layers):
  L0 abstract_line: "Overview <first paragraph>", at most 200 chars,
     one line, cut at a word boundary.
  L1 overview: the first heading plus successive text blocks, at most
     1000 chars, cut at a word boundary.
  L2 content: every text-bearing block joined by a blank line, in
     document order.
  block_count: the total block count of the parsed document.

Expected (level = overview — only L1):
  overview present; abstract_line and content withheld (null).

Error paths:
  a missing document -> NOT_FOUND
  no document:read scope -> FORBIDDEN
