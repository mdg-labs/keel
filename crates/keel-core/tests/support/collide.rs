//! The inputs of the convergence suite and how they become commands.
//!
//! A case is a starting workspace, 2 to 4 replicas of it and, per round, a list of command
//! selectors per replica. The commands are the generator's (`support::generator::command`): the
//! same four selector bytes, read against the document of the replica that runs them, except the
//! moves, reorders and restores, which [`command_for`] aims better. The strategies here decide
//! which bytes are drawn, so that replicas aim at the same entities (small selectors pick the
//! first few items, projects and statuses on every replica, and in some rounds every replica
//! runs the very same selectors, or one replica changes a project's key prefix while the others
//! create items in it, change its prefix too or create a project with the new prefix) and the
//! commands that collide are common.
#![allow(dead_code)]

use proptest::prelude::*;

use keel_core::{Command, Node, NodeId, Place, allowed_parent};

use crate::support::generator::{World, command, key};

/// How often each generator kind (the first selector byte, as `generator::command` reads it)
/// is drawn, with the command it makes. Every kind has a weight above 0, so every command
/// variant is reachable; items, moves and the schema edits that conflict with them weigh most.
pub const KINDS: [(&str, u32); 52] = [
    ("create_person", 2),
    ("update_person", 2),
    ("delete_person", 2),
    ("restore_person", 3),
    ("create_project", 3),
    ("rename_project", 2),
    ("delete_project", 2),
    ("restore_project", 3),
    ("create_item", 30),
    ("update_item", 6),
    ("set_description", 3),
    ("set_status", 6),
    ("set_assignees", 3),
    ("move_item", 18),
    ("reorder_item", 10),
    ("delete_item", 8),
    ("restore_item", 5),
    ("create_workflow", 2),
    ("rename_workflow", 2),
    ("add_status", 3),
    ("rename_status", 2),
    ("reorder_status", 3),
    ("set_status_category", 4),
    ("set_transitions", 3),
    ("delete_status", 4),
    ("set_project_workflow", 3),
    ("create_field", 3),
    ("rename_field", 2),
    ("set_field_required", 2),
    ("add_field_option", 2),
    ("rename_field_option", 2),
    ("reorder_field_option", 4),
    ("delete_field_option", 2),
    ("change_field_type", 3),
    ("delete_field", 2),
    ("restore_field", 4),
    ("enable_field_for_project", 2),
    ("disable_field_for_project", 3),
    ("set_field_value", 6),
    ("batch", 10),
    ("rename_workspace", 2),
    ("create_view", 1),
    ("rename_view", 1),
    ("update_view", 2),
    ("reorder_view", 1),
    ("delete_view", 1),
    ("restore_view", 1),
    ("set_project_key_prefix", 3),
    ("add_dependency", 5),
    ("remove_dependency", 2),
    ("add_attachment", 4),
    ("remove_attachment", 3),
];

/// One command's selectors: `[kind, b, c, d]`.
pub type Op = [u8; 4];

/// What a workspace starts as, before it is copied to the replicas: the generator's seed
/// workspace plus this many more of each.
#[derive(Debug, Clone)]
pub struct Setup {
    pub people: u8,
    pub projects: u8,
    pub workflows: u8,
    pub fields: u8,
    /// Which of a person, a field, a project and an item start out deleted (bits 0 to 3), so
    /// that a restore has something to aim at from the first round.
    pub deleted: u8,
    /// How many `CreateItem`s there are, each aimed at what exists when its wave runs by
    /// selectors drawn from `item_seed` (see [`Setup::item_selectors`]). A count and a seed
    /// shrink in a few runs, where a list of selectors would take hundreds of whole cases.
    pub items: usize,
    pub item_seed: u64,
}

impl Setup {
    /// The `[b, c, d]` selectors of each item: the first few entities most of the time, any
    /// now and then, as [`op`] draws them.
    pub fn item_selectors(&self) -> Vec<[u8; 3]> {
        let mut state = self.item_seed;
        let mut next = move || {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            (z ^ (z >> 31)).to_le_bytes()
        };
        (0..self.items)
            .map(|_| {
                let r = next();
                let small = |pick: u8, raw: u8| if pick.is_multiple_of(5) { raw } else { raw % 3 };
                let last = if r[4].is_multiple_of(5) {
                    if r[5].is_multiple_of(16) {
                        r[5] + 1
                    } else {
                        r[5]
                    }
                } else {
                    1 + r[5] % 5
                };
                [small(r[0], r[1]), small(r[2], r[3]), last]
            })
            .collect()
    }
}

/// The most replicas a case has; a case that has fewer leaves the rest of each round unused.
pub const MAX_REPLICAS: usize = 4;

/// What every replica runs in one round: its commands, with no delivery in between.
pub type Round = [Vec<Op>; MAX_REPLICAS];

/// One input of the suite.
#[derive(Debug, Clone)]
pub struct Case {
    pub setup: Setup,
    /// How many of the replicas of each round are used, 2 to [`MAX_REPLICAS`].
    pub replicas: usize,
    /// The commands, then a randomized delivery, for each round.
    pub rounds: Vec<Round>,
    /// Per replica, how far its clock starts after the setup's and how fast it runs.
    pub clocks: [(u32, i64); MAX_REPLICAS],
    /// Drives every delivery decision and the IDs the replicas draw.
    pub seed: u64,
}

fn selector() -> impl Strategy<Value = u8> {
    // Mostly the first few entities, so replicas pick the same ones; now and then any.
    prop_oneof![8 => 0u8..3, 2 => any::<u8>()]
}

fn last_selector() -> impl Strategy<Value = u8> {
    // A multiple of 16 makes the generator write a very long text or a batch of 80 items; the
    // rare raw draw keeps those commands reachable without making every case slow.
    prop_oneof![
        16 => 1u8..6,
        3 => any::<u8>().prop_map(|d| if d.is_multiple_of(16) { d + 1 } else { d }),
        1 => any::<u8>(),
    ]
}

fn kind() -> impl Strategy<Value = u8> {
    let weighted: Vec<(u32, Just<u8>)> = KINDS
        .iter()
        .enumerate()
        .map(|(at, (_, weight))| (*weight, Just(u8::try_from(at).unwrap())))
        .collect();
    proptest::strategy::Union::new_weighted(weighted)
}

pub fn op() -> impl Strategy<Value = Op> {
    (kind(), selector(), selector(), last_selector()).prop_map(|(k, b, c, d)| [k, b, c, d])
}

fn setup() -> impl Strategy<Value = Setup> {
    (
        0u8..3,
        0u8..3,
        0u8..3,
        0u8..3,
        prop_oneof![5 => Just(0u8), 5 => 0u8..16],
        prop_oneof![
            8 => 0usize..6,
            2 => 6usize..20,
            1 => 20usize..46,
        ],
        any::<u64>(),
    )
        .prop_map(
            |(people, projects, workflows, fields, deleted, items, item_seed)| Setup {
                people,
                projects,
                workflows,
                fields,
                deleted,
                items,
                item_seed,
            },
        )
}

/// A rename, update, reorder, delete or restore of one of the first views, which every replica
/// runs in a round that draws it (`case`).
fn shared_view_op() -> impl Strategy<Value = Op> {
    (
        prop_oneof![
            3 => Just(42u8),
            3 => Just(43u8),
            2 => Just(44u8),
            1 => Just(45u8),
            1 => Just(46u8),
        ],
        0u8..3,
        0u8..3,
        1u8..6,
    )
        .prop_map(|(kind, b, c, d)| [kind, b, c, d])
}

/// What the replicas run in a round besides their own commands: the first replica deletes a
/// view and restores it, and each of the others renames the same view, so that a restore races
/// with another replica's write to the view it restores. The first replica's delete is refused
/// when the view is deleted already, and its restore then brings that view back.
fn view_restore_race() -> impl Strategy<Value = [Vec<Op>; MAX_REPLICAS]> {
    (0u8..3, 1u8..6).prop_map(|(b, d)| {
        let racing = vec![[42, b, 0, d]];
        [
            vec![[45, b, 0, d], [46, b, 0, d]],
            racing.clone(),
            racing.clone(),
            racing,
        ]
    })
}

/// What the replicas run in a round besides their own commands: the first replica changes the
/// key prefix of the first project, the second creates an item in it (under the old prefix, as
/// far as it knows), the third changes the prefix to another one and the fourth creates a
/// project with the first one's new prefix. The prefixes come from the pool `pool_names` draws
/// from, so that the fourth takes the first's. The commands are refused when there is no project.
fn prefix_race() -> impl Strategy<Value = [Vec<Op>; MAX_REPLICAS]> {
    (0u8..3).prop_map(|c| {
        [
            vec![[47, 0, c, 2]],
            vec![[8, 0, 0, 1]],
            vec![[47, 0, (c + 1) % 3, 2]],
            vec![[4, 0, c, 2]],
        ]
    })
}

/// What the replicas run in a round besides their own commands, with the same selectors on every
/// replica, so that each aims at the same two items of one project (`RACING_DEPENDENCY` takes
/// both ends from one list, so that exchanging the selectors gives the opposite pair). Either the
/// first replica adds a dependency from the first item to the second, the second adds the
/// opposite one (a cycle once they meet), and the third and the fourth add the first one's pair
/// again (duplicate rows); or every replica adds the pair and removes it again (each removes the
/// row it wrote, and the rows of the others stay). The commands are refused when there are no two
/// items to aim at.
fn dependency_race() -> impl Strategy<Value = [Vec<Op>; MAX_REPLICAS]> {
    (0u8..2, 1u8..6, proptest::bool::ANY).prop_map(|(shift, d, removing)| {
        let (first, second) = (
            [RACING_DEPENDENCY, shift, shift + 1, d],
            [RACING_DEPENDENCY, shift + 1, shift, d],
        );
        if removing {
            let undo = [49, shift, 0, d | 1];
            [
                vec![first, undo],
                vec![first, undo],
                vec![first, undo],
                vec![first, undo],
            ]
        } else {
            [vec![first], vec![second], vec![first], vec![first]]
        }
    })
}

/// What the replicas run in a round besides their own commands: either every replica attaches one
/// content to one node (two entries of one content once they meet), or the first two replicas each
/// take a different content off the first node that holds any (both removals must stay).
fn attachment_race() -> impl Strategy<Value = [Vec<Op>; MAX_REPLICAS]> {
    (0u8..3, 0u8..3, 1u8..4, proptest::bool::ANY).prop_map(|(b, c, d, removing)| {
        if removing {
            let take = |content| vec![[51, 0, content, d]];
            [take(0), take(1), take(0), take(1)]
        } else {
            let attach = vec![[50, b, c, d]];
            [attach.clone(), attach.clone(), attach.clone(), attach]
        }
    })
}

/// What the replicas run in a round besides their own commands: they enable and disable fields
/// of the first project at once. Either every replica works on one field (the first and the
/// third take it out and put it back, the others only take it out, so that two writes of its
/// entry meet), or each replica enables one field and disables the next, so that writes of
/// different fields meet. A command that finds the field as it asks changes nothing, and all of
/// them are refused when there is no project or no field.
fn field_race() -> impl Strategy<Value = [Vec<Op>; MAX_REPLICAS]> {
    (0u8..3, 1u8..6, proptest::bool::ANY).prop_map(|(b, d, one_field)| {
        let enable = |field: u8| [36, field, 0, d];
        let disable = |field: u8| [37, field, 0, d];
        std::array::from_fn(|replica| {
            let at = b + u8::try_from(replica).unwrap();
            if !one_field {
                vec![enable(at), disable(at + 1)]
            } else if replica % 2 == 0 {
                vec![disable(b), enable(b)]
            } else {
                vec![disable(b)]
            }
        })
    })
}

fn commands_of_a_replica() -> impl Strategy<Value = Vec<Op>> {
    // The strategy shrinks towards its first branch: a replica that does nothing in the round.
    prop_oneof![
        1 => Just(Vec::new()),
        6 => proptest::collection::vec(op(), 1..4),
    ]
}

pub fn case() -> impl Strategy<Value = Case> {
    // Mostly two replicas: every replica adds an import, an index rebuild and a normalization
    // to each delivery. A case always draws the commands of four replicas and uses the first
    // `replicas` of them, so that the number of replicas shrinks without redrawing the rest.
    let replicas = prop_oneof![7 => Just(2usize), 2 => Just(3usize), 1 => Just(4usize)];
    // In one round of two, every replica runs the same commands: each makes the project, the
    // field, the status or the item that the others make, so the same names, prefixes and
    // display keys are taken twice.
    let round = prop_oneof![
        1 => proptest::array::uniform4(commands_of_a_replica()),
        1 => commands_of_a_replica().prop_map(|ops| [ops.clone(), ops.clone(), ops.clone(), ops]),
    ];
    // More rounds than not add one of these races, since chance seldom brings their situations
    // about: views are few and a meeting of two replicas on one of them is rare, while each view
    // command costs a commit that every later index rebuild derives the history of. The weights
    // are what keep the minimums of the suite out of reach of a correct run.
    let extra = prop_oneof![
        8 => Just([Vec::new(), Vec::new(), Vec::new(), Vec::new()]),
        1 => shared_view_op().prop_map(|op| [vec![op], vec![op], vec![op], vec![op]]),
        2 => view_restore_race(),
        3 => prefix_race(),
        3 => dependency_race(),
        4 => attachment_race(),
    ];
    // Drawn on its own, so that it takes no share from the races above.
    let fields = prop_oneof![
        4 => Just([Vec::new(), Vec::new(), Vec::new(), Vec::new()]),
        1 => field_race(),
    ];
    let round = (round, extra, fields).prop_map(|(mut round, extra, fields)| {
        for more in [extra, fields] {
            for (ops, more) in round.iter_mut().zip(more) {
                ops.extend(more);
            }
        }
        round
    });
    (
        setup(),
        replicas,
        proptest::collection::vec(round, 1..4),
        proptest::array::uniform4((0u32..50_000, 1i64..3_000)),
        any::<u64>(),
    )
        .prop_map(|(setup, replicas, rounds, clocks, seed)| Case {
            setup,
            replicas,
            rounds,
            clocks,
            seed,
        })
}

/// The kind byte of the dependency the cycle race adds. The generator's `add_dependency` (kind
/// 48) picks its first end among all the shown items and its second among those of the first's
/// project, so exchanging two selectors does not give the opposite pair; this kind picks both
/// ends from one list, the shown items of one project, and does.
pub const RACING_DEPENDENCY: u8 = 52;

/// The command `op` selects in `world`: the generator's, with the names that must collide made
/// to (the key prefix of a new project, the name of a new field and of a new status come from a
/// pool of two or three when `d` is even, so two replicas that each add one often add the same),
/// and with the moves, reorders, restores and the racing dependency aimed at nodes the core
/// accepts them for. `None` when there is nothing to aim at.
pub fn command_for(world: &World, counter: &mut u32, op: Op) -> Option<Command> {
    let [kind, b, c, d] = op;
    let aimed = match kind {
        7 => restore_project(world, b),
        13 => move_item(world, b, c, d),
        14 => reorder_item(world, b, c),
        16 => restore_item(world, b),
        RACING_DEPENDENCY => racing_dependency(world, b, c, d),
        _ => None,
    };
    if let Some(next) = aimed {
        *counter += 1;
        return Some(next);
    }
    if matches!(kind, 7 | 13 | 14 | 16 | RACING_DEPENDENCY) {
        *counter += 1;
        return None;
    }
    let mut next = command(world, counter, op)?;
    pool_names(&mut next, c, d);
    Some(next)
}

/// The generator's moves, reorders and restores aim at any node, and most of what they build is
/// refused (a node of another project, one that is not deleted). The functions that follow aim at
/// nodes the command accepts in the document it reads, so that two replicas that pick the same
/// selectors make the same kind of change to the same place.
fn live_items(world: &World) -> Vec<&Node> {
    world
        .nodes
        .iter()
        .map(|(node, _)| node)
        .filter(|node| node.is_live() && !world.hidden(node.id))
        .collect()
}

fn restore_item(world: &World, b: u8) -> Option<Command> {
    let deleted: Vec<&Node> = world
        .nodes
        .iter()
        .map(|(node, _)| node)
        .filter(|node| !node.is_live())
        .collect();
    Some(Command::RestoreItem {
        id: crate::support::generator::pick(&deleted, b)?.id,
    })
}

fn restore_project(world: &World, b: u8) -> Option<Command> {
    let deleted: Vec<&Node> = world
        .projects
        .iter()
        .filter(|project| !project.is_live())
        .collect();
    Some(Command::RestoreProject {
        id: crate::support::generator::pick(&deleted, b)?.id,
    })
}

/// Whether `node` is `of` or lies below it.
pub fn inside(world: &World, node: NodeId, of: NodeId) -> bool {
    let mut at = Some(node);
    while let Some(current) = at {
        if current == of {
            return true;
        }
        at = world.parent_of(current);
    }
    false
}

/// A dependency between two items of one project: the project is the `d`th of those that have
/// two shown items, and the ends are the `b`th and the `c`th of the shown items of that project.
/// Replicas that read the same project with the same selectors in the other order aim at the
/// opposite pair. Both ends are one item, which the core refuses, when the selectors name the
/// same place.
fn racing_dependency(world: &World, b: u8, c: u8, d: u8) -> Option<Command> {
    let projects: Vec<Vec<&Node>> = world
        .projects
        .iter()
        .filter(|project| project.is_live())
        .map(|project| {
            live_items(world)
                .into_iter()
                .filter(|node| world.project_of(node.id).map(|p| p.id) == Some(project.id))
                .collect::<Vec<_>>()
        })
        .filter(|items| items.len() >= 2)
        .collect();
    let items = crate::support::generator::pick(&projects, d)?;
    Some(Command::AddDependency {
        from: crate::support::generator::pick(items, b)?.id,
        to: crate::support::generator::pick(items, c)?.id,
    })
}

fn move_item(world: &World, b: u8, c: u8, d: u8) -> Option<Command> {
    let items = live_items(world);
    let item = *crate::support::generator::pick(&items, b)?;
    let project = world.project_of(item.id)?.id;
    let targets: Vec<&Node> = world
        .everything()
        .into_iter()
        .filter(|node| {
            node.is_live()
                && !world.hidden(node.id)
                && allowed_parent(item.kind, node.kind)
                && !inside(world, node.id, item.id)
                && world.project_of(node.id).map(|p| p.id) == Some(project)
        })
        .collect();
    let target = *crate::support::generator::pick(&targets, c)?;
    let siblings: Vec<&Node> = world
        .nodes
        .iter()
        .filter(|(node, parent)| *parent == target.id && node.is_live() && node.id != item.id)
        .map(|(node, _)| node)
        .collect();
    Some(Command::MoveItem {
        id: item.id,
        new_parent: target.id,
        place: if d.is_multiple_of(2) {
            crate::support::generator::pick(&siblings, d)
                .map_or(Place::Last, |node| Place::After(node.id))
        } else if d % 4 == 1 {
            Place::First
        } else {
            Place::Last
        },
    })
}

fn reorder_item(world: &World, b: u8, c: u8) -> Option<Command> {
    let items = live_items(world);
    let item = *crate::support::generator::pick(&items, b)?;
    let project = world.project_of(item.id)?.id;
    let mut mates: Vec<&Node> = items
        .iter()
        .copied()
        .filter(|node| {
            node.id != item.id && world.project_of(node.id).map(|p| p.id) == Some(project)
        })
        .collect();
    mates.sort_by(|left, right| (&left.rank, left.id).cmp(&(&right.rank, right.id)));
    // A gap between two neighbours in rank order: before the first, after the last, or between
    // two that follow each other.
    let gap = usize::from(c) % (mates.len() + 1);
    let lower = gap.checked_sub(1).map(|at| mates[at].id);
    let upper = mates.get(gap).map(|node| node.id);
    Some(Command::ReorderItem {
        id: item.id,
        between: (lower, upper),
    })
}

fn pool_names(next: &mut Command, c: u8, d: u8) {
    match next {
        Command::CreateProject { key_prefix, .. }
        | Command::SetProjectKeyPrefix { key_prefix, .. }
            if d.is_multiple_of(2) =>
        {
            *key_prefix = key(u32::from(c % 3));
        }
        Command::CreateField { name, .. } if d.is_multiple_of(2) => {
            *name = format!("Field {}", c % 2);
        }
        Command::AddStatus { name, .. } if d.is_multiple_of(2) => {
            *name = format!("Added {}", c % 2);
        }
        Command::Batch { commands } => {
            for inner in commands {
                pool_names(inner, c, d);
            }
        }
        _ => {}
    }
}
