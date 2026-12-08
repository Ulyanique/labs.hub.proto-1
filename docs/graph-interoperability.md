# Graph interoperability: evidence and next contract step

**Status:** local research proposal; no shared graph contract or package has been
accepted. **Date:** 2026-12-05. External repositories were read at pinned PR
heads only; they were not modified and their test suites were not run here.

This follows H-18's capability-first rule and the next step in
[`organ-prototype-review.md`](organ-prototype-review.md): define comparable
fixtures before choosing or merging graph implementations.

## Evidence snapshot

| Candidate | Pinned source | Relevant implementation |
|---|---|---|
| `organ.lab.proto-1` | PR #1 head `da7cb7eea1de2ef4aff2bea60dbd52f484c26421` | [`types.ts`](https://github.com/Ulyanique/organ.lab.proto-1/blob/da7cb7eea1de2ef4aff2bea60dbd52f484c26421/src/core/graph/types.ts), [`graph-ops.ts`](https://github.com/Ulyanique/organ.lab.proto-1/blob/da7cb7eea1de2ef4aff2bea60dbd52f484c26421/src/core/graph/graph-ops.ts), [`persistence.ts`](https://github.com/Ulyanique/organ.lab.proto-1/blob/da7cb7eea1de2ef4aff2bea60dbd52f484c26421/src/core/graph/persistence.ts) |
| `organ.lab.proto-2` | PR #2 head `a1fd9abc914e6551ac51ec09d94203bda1558ebf` | [`types.ts`](https://github.com/Ulyanique/organ.lab.proto-2/blob/a1fd9abc914e6551ac51ec09d94203bda1558ebf/src/graph/types.ts), [`queries.ts`](https://github.com/Ulyanique/organ.lab.proto-2/blob/a1fd9abc914e6551ac51ec09d94203bda1558ebf/src/graph/queries.ts), [`persistence.ts`](https://github.com/Ulyanique/organ.lab.proto-2/blob/a1fd9abc914e6551ac51ec09d94203bda1558ebf/src/graph/persistence.ts), [`interchange.ts`](https://github.com/Ulyanique/organ.lab.proto-2/blob/a1fd9abc914e6551ac51ec09d94203bda1558ebf/src/graph/interchange.ts) |

These are two versions of one `organ` idea, not two independent adopters.

## Do not conflate four layers

1. **Graph data model:** node identity, node type, parameters, edges, ports.
2. **Graph behavior:** which connections are valid, whether cycles are allowed,
   how multi-input ports behave.
3. **Persistence document:** storage key, schema version and migration history.
4. **Exchange envelope:** how a file or link identifies its producer and payload.

Sharing an envelope does not imply that two applications interpret the graph
or its parameters the same way.

## Structural differences

| Concern | proto-1 | proto-2 | Interoperability consequence |
|---|---|---|---|
| Node | `id/type/x/y/params`; parameter values are `number | string` | `id/type/x/y/params`; parameter values are `number | number[]` | Same outer fields, but parameter encodings and node specs are not a common contract. |
| Edge | `id/from/to`; a node definition declares one input and one output type | `id/from/fromPort/to/toPort`; node specs declare typed port arrays and optional `multi` inputs | Port indices and multi-input semantics cannot be represented losslessly by proto-1. |
| Port types | `scale`, `note`, `audio` | `clock`, `ctx`, `note`, `audio` | Some labels overlap; `scale` and `ctx` must not be equated without an explicit mapping. |
| Connection validation | `connectEdges` rejects self-links, duplicate endpoint pairs and cycles; replaces an existing `scale` input | `checkConnection` checks direction, node/port existence, type, duplicate, cycle; `connect` enforces the destination port's `multi` flag | Validation rules are materially different. |
| Import sanitation | Drops unknown/duplicate nodes, fills defaults, drops dangling/duplicate/self-loop edges; edge identity is deduplicated by `from>to` | Parses nodes and revalidates edges against the port catalogue, dropping invalid edges | A payload may load successfully while losing topology or node data. |

The proto-1 in-memory node definitions use a single input/output per node, not
port arrays. Proto-2's explicit ports are a capability, not a cosmetic field.
Projecting two edges between the same node pair but different ports to proto-1's
`from/to` shape would erase the distinction and its sanitizer would deduplicate
the pair. However, a review of the pinned proto-2 catalogue found no known
catalog-valid example: its nodes expose at most one output, and its multi-input
generators have inputs of different types. The parallel-port case is therefore
kept as a synthetic shape-only probe, not a passing application fixture.
Conversely, proto-1 edges have no port indices; proto-2's parser requires valid
port indices and will discard such edges.

Parameter names and meanings also differ even where `type` strings match. For
example, choice controls are persisted as strings in proto-1 and as numbers in
proto-2. A generic copier cannot safely translate a node merely because both
catalogues contain `organ` or `filter`.

## Persistence and exchange are different versions

- **proto-1 storage:** `GRAPH_SCHEMA_VERSION = 3`; code serializes
  `{ version: 3, savedAt: <ISO string>, graph }` under `organum.graph.v3` and
  accepts the older bare v2 graph. Its parser looks for an inner `graph`, but
  there is no `format` discriminator in this envelope.
- **proto-2 storage:** `PATCH_DOC_VERSION = 2`; migrations are tracked separately
  and include a v1 → v2 step.
- **proto-2 exchange:** `format: "labs.patch/1"` and envelope `version: 1` wrap
  the graph; the inner storage document version remains a separate concern.
  `app`, ISO `savedAt`, and optional `view` are also present.

There is a source inconsistency to resolve before adopting proto-1's envelope:
its exchange note shows `savedAt` as a number, while the pinned TypeScript type
and serializer use an ISO string. Do not normalize this by guessing which is
intended.

The two loaders are also asymmetric. At the pinned commits, tracing proto-1's
sanitizer shows that it can consume a wrapper containing a graph but ignores
port indices and may collapse distinct port edges. Tracing proto-2's parser
shows that it can reach a bare graph inside a legacy wrapper, but edges without
valid port indices do not survive validation. These are **static code-path
findings**, not a cross-repository integration test.

## Proposed next step — fixtures before a package

Do not pick a whole prototype and do not add a canonical graph package yet.
First agree on the scope: a transport envelope only, or a genuinely shared graph
schema. The latter requires shared node/type and parameter semantics, not just
renaming fields.

If owners want to test interoperability, create fixtures and adapter checks for:

1. a common single-input/single-output audio path, with explicit port mapping;
2. a multi-input generator graph, recording which proto-1 ports/types cannot be
   represented; keep same-node-pair/different-port topology as shape-only until
   a catalog-valid case exists;
3. unknown node types and parameters, with a declared preserve/reject/drop rule;
4. duplicate, dangling, self-loop and cyclic edges, with import outcomes stated
   separately from editor-time connection rules;
5. each storage/exchange version and every supported migration path.

A local, non-normative first pass at the data is in
[`graph-interoperability-fixtures-v0.1`](proposals/graph-interoperability-fixtures-v0.1/README.md).
Its hub test checks JSON/reference integrity only, not cross-repository
conformance. The adapter result should report retained, transformed, unsupported
and dropped fields. A successful parse is not proof of lossless round-trip. Only
after both owners agree on fixture semantics and tests run against pinned
candidates should the hub consider a versioned contract or package.

## Decision boundary

This document is a proposal, not a new global standard and not H-19. It does not
change `standards/`, either organ repository, or their open PRs. Any common
exchange contract must be accepted through the owner/Drive process described by
H-1 and H-7; until then proto-1 and proto-2 remain independent formats.
