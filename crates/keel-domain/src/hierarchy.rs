//! The hierarchy rules commands enforce on the movable tree: which kind may sit under which, and
//! when a move would put a node inside its own subtree.
//!
//! Projects are roots; epics live under projects; tasks under projects or epics; subtasks under
//! tasks. A merge can still produce a state that breaks these rules; the rules here are what a
//! single command checks before it writes.

use std::collections::HashSet;

use crate::ids::NodeId;
use crate::node::NodeKind;

/// Whether a node of kind `child` may have a node of kind `parent` as its parent.
#[must_use]
pub const fn allowed_parent(child: NodeKind, parent: NodeKind) -> bool {
    matches!(
        (child, parent),
        (NodeKind::Epic | NodeKind::Task, NodeKind::Project)
            | (NodeKind::Task, NodeKind::Epic)
            | (NodeKind::Subtask, NodeKind::Task)
    )
}

/// A read-only view of the tree's parent links.
pub trait TreeView {
    /// The parent of `node`, or `None` for a root and for a node the tree does not hold. A
    /// soft-deleted parent is still the parent: tombstoned nodes keep their place in the tree.
    fn parent(&self, node: NodeId) -> Option<NodeId>;
}

/// Whether moving `node` under `new_parent` would put `node` inside its own subtree: `new_parent`
/// is `node` itself or one of its descendants.
///
/// The check walks the ancestors of `new_parent`. A tree that already loops there is damaged
/// beyond what a move can answer for, so the walk reports a cycle instead of running forever or
/// letting the move through.
#[must_use]
pub fn would_create_cycle(tree: &impl TreeView, node: NodeId, new_parent: NodeId) -> bool {
    let mut seen = HashSet::new();
    let mut current = Some(new_parent);
    while let Some(id) = current {
        if id == node || !seen.insert(id) {
            return true;
        }
        current = tree.parent(id);
    }
    false
}

/// What placing a node needs to know of the nodes around it.
pub trait PlaceView: TreeView {
    /// The kind of `node`, or `None` for a node the tree does not hold.
    fn kind(&self, node: NodeId) -> Option<NodeKind>;
    /// Whether `node` is not deleted. A node the tree does not hold is not live.
    fn is_live(&self, node: NodeId) -> bool;
}

/// Where a live node is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// A root of the tree: a project.
    Root,
    /// Under this live node: its parent in the tree or, when its parent is deleted, the nearest
    /// live ancestor, whatever the hierarchy allows there.
    Under(NodeId),
    /// Nowhere: every ancestor above a deleted one is deleted too (a deleted project and what
    /// hangs below it), or the tree is damaged.
    Hidden,
}

/// The most ancestors [`placement`] looks at: more than any tree the hierarchy allows holds, so
/// that a damaged tree that loops ends the walk instead of going on forever.
const MAX_PLACEMENT_STEPS: usize = 4_096;

/// Where `node` is shown, taking it as live whether it is or not (a command asks it of a node it
/// is about to restore).
///
/// A node whose parent is live is shown under it, provided the parent is shown. A node whose
/// parent is deleted is shown under the nearest live ancestor, and it is the same for every
/// kind: a task moved under an epic that was deleted at the same time is listed under the
/// project, and so is a subtask below a deleted task, which the hierarchy does not allow under
/// the epic or project it is then shown under; that is a misplaced node (ARCHITECTURE.md section
/// 4.1), shown as it is and not moved. Deleting a node marks the descendants it has, so what a
/// deletion covers is deleted itself; what is live below a deleted node got there some other way
/// (a concurrent move or create, or a restore of one marked node on its own) and is shown. A node
/// is hidden only when no live node is above some deleted one: below a deleted project, which
/// marks nothing. A project is a root.
#[must_use]
pub fn placement(view: &impl PlaceView, node: NodeId) -> Placement {
    if view.kind(node).is_none() {
        return Placement::Hidden;
    }
    let mut at = node;
    let mut first = None;
    for _ in 0..MAX_PLACEMENT_STEPS {
        let Some(parent) = view.parent(at) else {
            return first.map_or(Placement::Root, Placement::Under);
        };
        let mut ancestor = parent;
        let mut hops = 0;
        while !view.is_live(ancestor) {
            hops += 1;
            let Some(up) = view.parent(ancestor).filter(|_| hops < MAX_PLACEMENT_STEPS) else {
                return Placement::Hidden;
            };
            ancestor = up;
        }
        first.get_or_insert(ancestor);
        at = ancestor;
    }
    Placement::Hidden
}

#[cfg(test)]
mod placing {
    use std::collections::HashMap;

    use super::*;
    use crate::ids::{IdSourceExt, SeededIdSource};

    struct Tree {
        nodes: HashMap<NodeId, (NodeKind, Option<NodeId>, bool)>,
    }

    impl TreeView for Tree {
        fn parent(&self, node: NodeId) -> Option<NodeId> {
            self.nodes.get(&node).and_then(|(_, parent, _)| *parent)
        }
    }

    impl PlaceView for Tree {
        fn kind(&self, node: NodeId) -> Option<NodeKind> {
            self.nodes.get(&node).map(|(kind, _, _)| *kind)
        }

        fn is_live(&self, node: NodeId) -> bool {
            self.nodes.get(&node).is_some_and(|(_, _, live)| *live)
        }
    }

    fn ids() -> [NodeId; 6] {
        let source = SeededIdSource::new(3);
        std::array::from_fn(|_| source.next_id())
    }

    #[test]
    fn a_live_parent_is_the_place() {
        let [project, epic, task, ..] = ids();
        let tree = Tree {
            nodes: HashMap::from([
                (project, (NodeKind::Project, None, true)),
                (epic, (NodeKind::Epic, Some(project), true)),
                (task, (NodeKind::Task, Some(epic), true)),
            ]),
        };
        assert_eq!(placement(&tree, project), Placement::Root);
        assert_eq!(placement(&tree, task), Placement::Under(epic));
    }

    #[test]
    fn a_node_below_a_deleted_one_is_shown_under_the_nearest_live_ancestor() {
        let [project, epic, task, sub, other, ..] = ids();
        let tree = Tree {
            nodes: HashMap::from([
                (project, (NodeKind::Project, None, true)),
                (epic, (NodeKind::Epic, Some(project), false)),
                (task, (NodeKind::Task, Some(epic), true)),
                (sub, (NodeKind::Subtask, Some(task), true)),
                (other, (NodeKind::Subtask, Some(epic), true)),
            ]),
        };
        assert_eq!(placement(&tree, task), Placement::Under(project));
        // The subtask is under a live task, which is shown.
        assert_eq!(placement(&tree, sub), Placement::Under(task));
        // A subtask cannot be a child of the project, and is shown there all the same.
        assert_eq!(placement(&tree, other), Placement::Under(project));
    }

    #[test]
    fn a_deleted_project_shows_nothing_below_it() {
        let [project, epic, task, ..] = ids();
        let tree = Tree {
            nodes: HashMap::from([
                (project, (NodeKind::Project, None, false)),
                (epic, (NodeKind::Epic, Some(project), true)),
                (task, (NodeKind::Task, Some(epic), true)),
            ]),
        };
        assert_eq!(placement(&tree, epic), Placement::Hidden);
        assert_eq!(placement(&tree, task), Placement::Hidden);
    }

    #[test]
    fn a_subtask_below_a_deleted_task_is_shown_under_the_epic() {
        let [project, epic, task, sub, ..] = ids();
        let tree = Tree {
            nodes: HashMap::from([
                (project, (NodeKind::Project, None, true)),
                (epic, (NodeKind::Epic, Some(project), true)),
                (task, (NodeKind::Task, Some(epic), false)),
                (sub, (NodeKind::Subtask, Some(task), true)),
            ]),
        };
        assert_eq!(placement(&tree, sub), Placement::Under(epic));
    }

    #[test]
    fn a_tree_that_loops_ends_the_walk() {
        let [a, b, ..] = ids();
        let tree = Tree {
            nodes: HashMap::from([
                (a, (NodeKind::Epic, Some(b), false)),
                (b, (NodeKind::Task, Some(a), false)),
            ]),
        };
        assert_eq!(placement(&tree, a), Placement::Hidden);
    }
}

#[cfg(test)]
mod allowed_parents {
    use super::*;
    use NodeKind::{Epic, Project, Subtask, Task};

    const KINDS: [NodeKind; 4] = [Project, Epic, Task, Subtask];

    #[test]
    fn the_full_table_of_child_and_parent_kinds() {
        let allowed = [
            (Epic, Project),
            (Task, Project),
            (Task, Epic),
            (Subtask, Task),
        ];
        for child in KINDS {
            for parent in KINDS {
                assert_eq!(
                    allowed_parent(child, parent),
                    allowed.contains(&(child, parent)),
                    "{child:?} under {parent:?}"
                );
            }
        }
    }

    #[test]
    fn a_project_goes_under_no_node() {
        for parent in KINDS {
            assert!(!allowed_parent(Project, parent), "project under {parent:?}");
        }
    }

    #[test]
    fn an_epic_goes_under_neither_an_epic_nor_a_task() {
        assert!(!allowed_parent(Epic, Epic));
        assert!(!allowed_parent(Epic, Task));
        assert!(!allowed_parent(Epic, Subtask));
    }

    #[test]
    fn a_task_goes_under_no_subtask() {
        assert!(!allowed_parent(Task, Subtask));
        assert!(!allowed_parent(Task, Task));
    }

    #[test]
    fn a_subtask_goes_under_neither_a_project_nor_an_epic() {
        assert!(!allowed_parent(Subtask, Project));
        assert!(!allowed_parent(Subtask, Epic));
        assert!(!allowed_parent(Subtask, Subtask));
    }

    #[test]
    fn the_permitted_pairs_are_allowed() {
        assert!(allowed_parent(Epic, Project));
        assert!(allowed_parent(Task, Project));
        assert!(allowed_parent(Task, Epic));
        assert!(allowed_parent(Subtask, Task));
    }
}

#[cfg(test)]
mod move_into_own_subtree {
    use std::collections::HashMap;

    use super::*;
    use crate::ids::{IdSourceExt, SeededIdSource};

    struct Tree(HashMap<NodeId, NodeId>);

    impl TreeView for Tree {
        fn parent(&self, node: NodeId) -> Option<NodeId> {
            self.0.get(&node).copied()
        }
    }

    /// `chain[0]` is the root and `chain[i + 1]` is a child of `chain[i]`.
    fn chain(len: usize) -> (Tree, Vec<NodeId>) {
        let ids = SeededIdSource::new(11);
        let nodes: Vec<NodeId> = (0..len).map(|_| ids.next_id()).collect();
        let parents = nodes.windows(2).map(|pair| (pair[1], pair[0])).collect();
        (Tree(parents), nodes)
    }

    #[test]
    fn a_node_cannot_move_under_itself_or_any_descendant_up_to_depth_four() {
        let (tree, nodes) = chain(5);
        for target in &nodes {
            assert!(
                would_create_cycle(&tree, nodes[0], *target),
                "root under {target}"
            );
        }
        for (depth, mover) in nodes.iter().enumerate() {
            for descendant in &nodes[depth..] {
                assert!(
                    would_create_cycle(&tree, *mover, *descendant),
                    "{mover} under {descendant}"
                );
            }
        }
    }

    #[test]
    fn a_node_may_move_under_an_ancestor_or_to_a_sibling_branch() {
        let (mut tree, nodes) = chain(5);
        let ids = SeededIdSource::new(12);
        let sibling_branch: NodeId = ids.next_id();
        let sibling_leaf: NodeId = ids.next_id();
        tree.0.insert(sibling_branch, nodes[0]);
        tree.0.insert(sibling_leaf, sibling_branch);

        assert!(!would_create_cycle(&tree, nodes[1], sibling_branch));
        assert!(!would_create_cycle(&tree, nodes[1], sibling_leaf));
        assert!(!would_create_cycle(&tree, nodes[4], nodes[0]));
        assert!(!would_create_cycle(&tree, nodes[4], nodes[2]));
        assert!(!would_create_cycle(&tree, nodes[4], nodes[3]));
    }

    #[test]
    fn a_tree_that_already_loops_above_the_target_refuses_the_move() {
        let (mut tree, nodes) = chain(3);
        tree.0.insert(nodes[0], nodes[2]);
        let outsider: NodeId = SeededIdSource::new(13).next_id();
        assert!(would_create_cycle(&tree, outsider, nodes[2]));
    }
}
