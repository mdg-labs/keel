---
id: M1-20
title: Search items with full-text search
type: feat
areas: [core]
risk: true
milestone: M1 – Core
parent: M1
blocked_by: [M1-14]
---

## Original report

From the kickoff brief:

> SQLite is only an **index that can be rebuilt at any time**, used for queries, filters and search.

> - **Must-have features:** … Plus custom fields, status workflows, filters and saved views, search,
>   keyboard-driven use, history.

Split from M1-14 ("Query items with filters, sorting and full-text search") to keep both under the
size guide; this item took over its search query, the FTS half of its hostile-input criterion, its
search criterion and its search benchmark.

## Summary

Adds full-text search over item titles and descriptions to the core: a `Query::Search` that
combines an FTS5 match with the filter AST and pagination.

## Design references

ARCHITECTURE.md §2 (`keel-index`: FTS5 search) and §3.2; open question Q12 (tokenizer); ADR-0002
rule 4 (reads only, never used to decide a write).

## Current state

Nothing yet. The `nodes_fts` table and its tokenizer come from M1-12, kept current by M1-13; the
filter AST, its SQL compiler and pagination come from M1-14.

## Proposed approach

- `Query::Search { text, filter, page }`, ranked by FTS5 `bm25`, then `rank`, then `id`.
- User search text is turned into an FTS5 expression by quoting each term and adding a prefix star;
  it is never passed to FTS5 raw. An empty or whitespace-only text returns an empty page.
- The filter is compiled by M1-14's compiler and joined to the match, so the read-time rules apply
  to search results too.

## Acceptance criteria

- [ ] `cargo test -p keel-core query::search` passes: finds items by title and description words,
      by prefix, and case- and diacritics-insensitive; deleted items are excluded unless the
      filter asks for them; a filter narrows the matches.
- [ ] Failure scenario reproduced: `cargo test -p keel-index query::hostile_search_text` — search
      text containing `'`, `"`, `--`, `;`, `*`, `NOT`, `NEAR(`, `)`, `:` and a lone `-` returns
      results or an empty list, never an SQL or FTS syntax error, and never matches rows it should
      not.
- [ ] `cargo test -p keel-core query::search_pagination_stable` passes: paging through 300 matches
      with page size 50 returns every match exactly once.
- [ ] On a 10,000-item workspace a search takes ≤ 100 ms on the maintainer's machine (`#[ignore]`
      benchmark; number in the report).
- [ ] Reachable via: `crates/keel-core/src/lib.rs` → `Query::Search`.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.

## Out of scope

- Search over attachments or comments (later milestones).
- Substring (trigram) search (Q12, only if prefix search proves too weak).
- The search UI and command palette (M2).

## Scope hint

`crates/keel-index/src/query/fts.rs`, `crates/keel-core/src/query.rs` · ~400 changed lines ·
Expected files: 5 reviewable (`crates/keel-index/src/query/{mod,fts}.rs`,
`crates/keel-core/src/{query,lib}.rs`, `crates/keel-core/tests/search.rs`)
