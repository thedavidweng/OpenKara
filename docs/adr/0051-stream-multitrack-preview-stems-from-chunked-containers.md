# ADR 0051 — Stream multitrack preview stems from chunked containers

Date: 2026-11-29
Status: accepted

## Context

Some Streaming Sources supply several audio stems in one container.
Singers need separate accompaniment, lead vocal, and backing vocal levels.
Source authors need a stable schema without service-specific code in the
host. Application maintainers must preserve single-stream compatibility,
source isolation, and the public-network boundary. Local registry tests
also need the same package owner binding as the official registry.

## Decision

Add `kind: "multitrack"` to Streaming Source protocol 2.3 for preview only.
Use a `kit_mux_v1` container descriptor and a bounded list of stem
specifications. The catalog adapter validates format, unique ids, roles,
extensions, headers, and declared media origins. The host owns transport
and container decoding. The source owns service authentication, entry
selection, rights checks, and lyric conversion. Keep the existing `media`
and `refusal` variants unchanged.

Use one sequential container stream with temporary preview files. Keep
stem playback in lockstep under ADR 0006. Do not create library songs or
retained separation files. Refuse multitrack import until an import contract
defines it.

Permit local registry access only through
`OPENKARA_DEV_TRUSTED_REGISTRY_ORIGINS`. Trust exact listed origins, not a
hostname family or port range. Apply the same check at each redirect.
Require manifest declarations for source media and resources.
`OPENKARA_DEV_OFFICIAL_REGISTRY_URL` changes only the official URL, not its
registry id or owner binding. Normal processes keep HTTPS and `PublicResolver`.

## Consequences

- Protocol 2.0 to 2.2 packages keep their existing results and behavior.
- A preview has 1 to 8 stems with at least one accompaniment stem.
- A source cannot choose local paths, credential keys, or another source id.
- The host contains no service URLs, signing rules, or service XML parser.
- A decoder consumes the full stem list and must preserve ADR 0006.
- An invalid descriptor fails with a typed error before playback or import.
- Development trust does not bypass archive integrity or header checks.
- A developer who overrides the official registry trusts its update behavior.
  These variables must not be set for normal application use.

The [source protocol](../references/contracts/streaming-source-protocol.md#multitrack-preview)
defines the wire schema. The
[source host](../references/contracts/source-host.md#development-registry-overrides)
defines development trust. Adapter and transport tests provide deterministic
evidence for compatibility and origin isolation.
