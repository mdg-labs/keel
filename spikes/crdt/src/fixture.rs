//! Deterministic generator of the synthetic Keel workspace and its edit history.
//!
//! The plan is a list of rounds. In a round every peer runs its own commands on its own replica
//! (so the commands of different peers are concurrent); at the end of the round all peers exchange
//! the updates they produced. The plan is library-neutral: both spikes replay the same commands.

use crate::model::*;
use crate::rng::Rng;

const LEVEL_NAMES: [&str; 4] = ["project", "epic", "task", "subtask"];
const STATUSES: [&str; 5] = ["backlog", "todo", "in_progress", "in_review", "done"];
const LABELS: [&str; 8] = [
    "bug", "feature", "docs", "infra", "ui", "core", "agent", "sync",
];
const WORDS: [&str; 48] = [
    "board",
    "list",
    "gantt",
    "calendar",
    "field",
    "status",
    "workflow",
    "view",
    "filter",
    "search",
    "index",
    "merge",
    "peer",
    "update",
    "snapshot",
    "history",
    "author",
    "client",
    "command",
    "schema",
    "migration",
    "task",
    "epic",
    "project",
    "subtask",
    "label",
    "due",
    "start",
    "owner",
    "review",
    "release",
    "spike",
    "decision",
    "risk",
    "tree",
    "order",
    "rank",
    "move",
    "delete",
    "restore",
    "export",
    "import",
    "sync",
    "relay",
    "keyboard",
    "shortcut",
    "palette",
    "theme",
];

#[derive(Clone, Debug)]
pub struct Scale {
    pub per_level: [usize; 4],
    /// Creation rounds per level.
    pub create_rounds: [usize; 4],
    pub edit_rounds: usize,
    pub cmds_per_peer_round: usize,
    pub peers: usize,
}

impl Scale {
    /// The ADR-0003 fixture: 10,000 items, 4 peers, ~57,000 field edits, ~5,000 moves.
    pub fn full() -> Scale {
        Scale {
            per_level: [10, 100, 1890, 8000],
            create_rounds: [1, 1, 2, 4],
            edit_rounds: 40,
            cmds_per_peer_round: 280,
            peers: 4,
        }
    }

    /// A small fixture for unit tests.
    pub fn small() -> Scale {
        Scale {
            per_level: [2, 4, 12, 30],
            create_rounds: [1, 1, 1, 2],
            edit_rounds: 6,
            cmds_per_peer_round: 20,
            peers: 3,
        }
    }

    pub fn total_items(&self) -> usize {
        self.per_level.iter().sum()
    }
}

pub struct Planned {
    pub cmd: Cmd,
    pub meta: CmdMeta,
}

pub struct Round {
    pub per_peer: Vec<Vec<Planned>>,
}

#[derive(Default, Debug, Clone)]
pub struct PlanStats {
    pub items: usize,
    pub commands: usize,
    pub edits: usize,
    pub field_sets: usize,
    pub moves: usize,
    pub reparents: usize,
    pub reorders: usize,
    pub desc_splices: usize,
    pub with_description: usize,
    pub description_bytes: usize,
}

pub struct Plan {
    pub peers: usize,
    pub rounds: Vec<Round>,
    pub stats: PlanStats,
    /// An item to read first after a cold load (middle of the creation order).
    pub probe_id: ItemId,
}

struct Sim {
    id: ItemId,
    level: usize,
    parent: Option<usize>,
    kids: Vec<usize>,
    desc_len: Option<usize>,
}

struct Gen {
    rng: Rng,
    items: Vec<Sim>,
    people: Vec<String>,
    clock_ms: i64,
    stats: PlanStats,
    next_key: usize,
}

const BASE_TS_MS: i64 = 1_760_000_000_000;

impl Gen {
    fn words(&mut self, lo: usize, hi: usize) -> String {
        let n = self.rng.range(lo, hi);
        (0..n)
            .map(|_| *self.rng.pick(&WORDS))
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn description(&mut self) -> String {
        let target = self.rng.range(1024, 5 * 1024);
        let mut s = String::with_capacity(target + 16);
        while s.len() < target {
            s.push_str(&self.words(6, 14));
            s.push_str(". ");
        }
        s
    }

    fn date(&mut self) -> String {
        format!(
            "2026-{:02}-{:02}",
            self.rng.range(1, 12),
            self.rng.range(1, 28)
        )
    }

    fn meta(&mut self, peer: usize, cmd: &str) -> CmdMeta {
        self.clock_ms += self.rng.range(5, 400) as i64;
        let agent = self.rng.below(10) == 0;
        let (author, client) = if agent {
            ("agent:claude".to_string(), "mcp".to_string())
        } else {
            (
                self.people[peer % self.people.len()].clone(),
                "desktop".to_string(),
            )
        };
        CmdMeta {
            author,
            client,
            cmd: cmd.to_string(),
            cmd_id: self.rng.uuid_like(),
            ts_ms: self.clock_ms,
        }
    }

    fn create_cmd(&mut self, level: usize, parent: Option<usize>) -> Cmd {
        let id = self.rng.uuid_like();
        self.next_key += 1;
        let key = format!("KEEL-{}", self.next_key);
        let title = self.words(3, 8);
        let status = STATUSES[self.rng.below(STATUSES.len())];
        let assignee = self.rng.pick(&self.people.clone()).clone();
        let created = BASE_TS_MS - self.rng.range(0, 90 * 86_400_000) as i64;
        let (start, due) = (self.date(), self.date());
        let labels = format!("{},{}", self.rng.pick(&LABELS), self.rng.pick(&LABELS));
        let fields: Fields = vec![
            ("id", FieldValue::Str(id.clone())),
            ("key", FieldValue::Str(key)),
            ("title", FieldValue::Str(title)),
            ("kind", FieldValue::Str(LEVEL_NAMES[level].to_string())),
            ("status", FieldValue::Str(status.to_string())),
            ("priority", FieldValue::Int(self.rng.below(5) as i64)),
            ("assignee", FieldValue::Str(assignee)),
            ("created_at", FieldValue::Int(created)),
            ("updated_at", FieldValue::Int(created)),
            ("start", FieldValue::Str(start)),
            ("due", FieldValue::Str(due)),
            ("estimate", FieldValue::Int(self.rng.range(1, 40) as i64)),
            ("labels", FieldValue::Str(labels)),
        ];
        let description = (self.rng.below(100) < 30).then(|| self.description());
        let desc_len = description.as_ref().map(String::len);
        if let Some(d) = &description {
            self.stats.with_description += 1;
            self.stats.description_bytes += d.len();
        }
        let idx = self.items.len();
        self.items.push(Sim {
            id: id.clone(),
            level,
            parent,
            kids: vec![],
            desc_len,
        });
        if let Some(p) = parent {
            self.items[p].kids.push(idx);
        }
        let parent_id = parent.map(|p| self.items[p].id.clone());
        Cmd::Create {
            id,
            parent: parent_id,
            pos: Pos::End,
            fields,
            description,
        }
    }

    fn set_fields_cmd(&mut self, idx: usize) -> Cmd {
        let n = self.rng.range(1, 3);
        let mut fields: Fields = Vec::new();
        while fields.len() < n {
            let (name, value) = match self.rng.below(8) {
                0 => ("title", FieldValue::Str(self.words(3, 8))),
                1 => (
                    "status",
                    FieldValue::Str(STATUSES[self.rng.below(5)].to_string()),
                ),
                2 => ("priority", FieldValue::Int(self.rng.below(5) as i64)),
                3 => (
                    "assignee",
                    FieldValue::Str(self.rng.pick(&self.people.clone()).clone()),
                ),
                4 => ("updated_at", FieldValue::Int(self.clock_ms)),
                5 => ("estimate", FieldValue::Int(self.rng.range(1, 40) as i64)),
                6 => ("due", FieldValue::Str(self.date())),
                _ => (
                    "labels",
                    FieldValue::Str(format!(
                        "{},{}",
                        self.rng.pick(&LABELS),
                        self.rng.pick(&LABELS)
                    )),
                ),
            };
            if fields.iter().all(|(k, _)| *k != name) {
                fields.push((name, value));
            }
        }
        self.stats.field_sets += fields.len();
        Cmd::SetFields {
            id: self.items[idx].id.clone(),
            fields,
        }
    }

    fn splice_cmd(&mut self, idx: usize) -> Cmd {
        let len = self.items[idx].desc_len.unwrap_or(0);
        let pos = self.rng.below(len + 1);
        let del = if self.rng.below(3) == 0 {
            self.rng.range(1, 20).min(len - pos)
        } else {
            0
        };
        let ins = if del > 0 && self.rng.below(2) == 0 {
            String::new()
        } else {
            self.words(2, 8)
        };
        self.items[idx].desc_len = Some(len - del + ins.len());
        self.stats.desc_splices += 1;
        Cmd::SpliceDescription {
            id: self.items[idx].id.clone(),
            pos,
            del,
            ins,
        }
    }

    fn move_cmd(&mut self, idx: usize, by_level: &[Vec<usize>]) -> Cmd {
        let level = self.items[idx].level;
        let old_parent = self.items[idx].parent.expect("level >= 1");
        let reparent = self.rng.below(10) < 3 && by_level[level - 1].len() > 1;
        let new_parent = if reparent {
            *self.rng.pick(&by_level[level - 1])
        } else {
            old_parent
        };
        self.items[old_parent].kids.retain(|&k| k != idx);
        let n = self.items[new_parent].kids.len();
        let at = self.rng.below(n + 1);
        self.items[new_parent].kids.insert(at, idx);
        self.items[idx].parent = Some(new_parent);
        self.stats.moves += 1;
        if new_parent == old_parent {
            self.stats.reorders += 1;
        } else {
            self.stats.reparents += 1;
        }
        Cmd::Move {
            id: self.items[idx].id.clone(),
            parent: Some(self.items[new_parent].id.clone()),
            pos: Pos::Index(at),
        }
    }
}

pub fn generate(scale: &Scale, seed: u64) -> Plan {
    let mut g = Gen {
        rng: Rng::new(seed),
        items: Vec::new(),
        people: Vec::new(),
        clock_ms: BASE_TS_MS,
        stats: PlanStats::default(),
        next_key: 0,
    };
    g.people = (0..12).map(|_| g.rng.uuid_like()).collect();
    let peers = scale.peers;
    let mut rounds: Vec<Round> = Vec::new();
    let mut by_level: Vec<Vec<usize>> = vec![vec![]; 4];

    for level in 0..4 {
        let total = scale.per_level[level];
        let nrounds = scale.create_rounds[level];
        let mut made = 0;
        for r in 0..nrounds {
            let upto = total * (r + 1) / nrounds;
            let mut per_peer: Vec<Vec<Planned>> = (0..peers).map(|_| vec![]).collect();
            let mut created = Vec::new();
            for c in made..upto {
                let peer = c % peers;
                let parent = (level > 0).then(|| *g.rng.pick(&by_level[level - 1]));
                let cmd = g.create_cmd(level, parent);
                created.push(g.items.len() - 1);
                let meta = g.meta(peer, cmd.name());
                per_peer[peer].push(Planned { cmd, meta });
            }
            made = upto;
            by_level[level].extend(created);
            rounds.push(Round { per_peer });
        }
    }
    let probe_id = g.items[g.items.len() / 2].id.clone();

    let n_items = g.items.len();
    let hot: Vec<usize> = (0..n_items.min(100))
        .map(|_| g.rng.below(n_items))
        .collect();
    let with_desc: Vec<usize> = (0..n_items)
        .filter(|&i| g.items[i].desc_len.is_some())
        .collect();
    let movable: Vec<usize> = (0..n_items).filter(|&i| g.items[i].level >= 1).collect();
    for _ in 0..scale.edit_rounds {
        let mut per_peer: Vec<Vec<Planned>> = (0..peers).map(|_| vec![]).collect();
        for (peer, bucket) in per_peer.iter_mut().enumerate() {
            for _ in 0..scale.cmds_per_peer_round {
                let kind = g.rng.below(100);
                let cmd = if kind < 85 {
                    let idx = if g.rng.below(20) == 0 {
                        *g.rng.pick(&hot)
                    } else {
                        g.rng.below(n_items)
                    };
                    g.set_fields_cmd(idx)
                } else if kind < 89 && !with_desc.is_empty() {
                    let idx = *g.rng.pick(&with_desc);
                    g.splice_cmd(idx)
                } else {
                    let idx = *g.rng.pick(&movable);
                    g.move_cmd(idx, &by_level)
                };
                let meta = g.meta(peer, cmd.name());
                bucket.push(Planned { cmd, meta });
            }
        }
        rounds.push(Round { per_peer });
    }

    g.stats.items = n_items;
    for round in &rounds {
        for p in round.per_peer.iter().flatten() {
            g.stats.commands += 1;
            g.stats.edits += p.cmd.edit_count();
        }
    }
    Plan {
        peers,
        rounds,
        stats: g.stats,
        probe_id,
    }
}

/// Creation-order id of item `n` of a plan, for tests that need to name items.
pub fn item_ids(plan: &Plan) -> Vec<ItemId> {
    let mut ids = Vec::new();
    for round in &plan.rounds {
        for p in round.per_peer.iter().flatten() {
            if let Cmd::Create { id, .. } = &p.cmd {
                ids.push(id.clone());
            }
        }
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_scale_meets_the_adr_fixture_numbers() {
        let plan = generate(&Scale::full(), 1);
        let s = &plan.stats;
        assert_eq!(s.items, 10_000);
        assert!(s.edits >= 100_000, "edits {}", s.edits);
        assert!(s.moves >= 4_500 && s.moves <= 5_500, "moves {}", s.moves);
        let pct = s.with_description * 100 / s.items;
        assert!((25..=35).contains(&pct), "description share {pct}%");
    }

    #[test]
    fn same_seed_same_plan() {
        let a = generate(&Scale::small(), 9);
        let b = generate(&Scale::small(), 9);
        assert_eq!(item_ids(&a), item_ids(&b));
        assert_eq!(a.probe_id, b.probe_id);
    }
}
