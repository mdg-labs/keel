//! Full-text search over title and description (Q12): FTS5 with the `unicode61` tokenizer,
//! diacritics folded (`remove_diacritics 2`), prefix indexes for 2 to 4 characters so `grö*`
//! style queries stay cheap. The queries themselves arrive with the search item.

/// Creates the FTS table. `node_id` is stored but not tokenized.
pub(crate) const CREATE: &str = "
CREATE VIRTUAL TABLE nodes_fts USING fts5(
    node_id UNINDEXED,
    title,
    description,
    tokenize = 'unicode61 remove_diacritics 2',
    prefix = '2 3 4'
);
";
