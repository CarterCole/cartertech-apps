//! An account's tree in memory: what is under what, what is in the trash, and which
//! shared folder covers a node. Pure, so that it is tested without a server.

use std::collections::{HashMap, HashSet};

use openworkplace_store::{FileNodeRow, FileTree, FolderShare};
use openworkplace_types::{AccountId, FileNodeId};

/// The deepest a node may lie, which also ends any loop a damaged row could make.
pub const MAX_DEPTH: usize = 64;

pub struct Tree<'a> {
    nodes: HashMap<FileNodeId, &'a FileNodeRow>,
    children: HashMap<Option<FileNodeId>, Vec<FileNodeId>>,
    shares: &'a [FolderShare],
}

impl<'a> Tree<'a> {
    pub fn new(rows: &'a FileTree) -> Self {
        let mut children: HashMap<_, Vec<_>> = HashMap::new();
        for node in &rows.nodes {
            children.entry(node.parent).or_default().push(node.id);
        }
        Tree {
            nodes: rows.nodes.iter().map(|n| (n.id, n)).collect(),
            children,
            shares: &rows.shares,
        }
    }

    pub fn node(&self, id: FileNodeId) -> Option<&'a FileNodeRow> {
        self.nodes.get(&id).copied()
    }

    /// The node and what it is in, nearest first.
    pub fn chain(&self, id: FileNodeId) -> Vec<&'a FileNodeRow> {
        let mut out = Vec::new();
        let mut next = Some(id);
        while let Some(node) = next.and_then(|id| self.node(id)) {
            if out.len() > MAX_DEPTH {
                break;
            }
            out.push(node);
            next = node.parent;
        }
        out
    }

    /// Whether the node, or a folder it is in, is in the trash.
    pub fn in_trash(&self, id: FileNodeId) -> bool {
        self.chain(id).iter().any(|n| n.trashed.is_some())
    }

    /// Whether `id` is `root` or lies under it.
    pub fn within(&self, id: FileNodeId, root: FileNodeId) -> bool {
        self.chain(id).iter().any(|n| n.id == root)
    }

    /// The node and everything under it.
    pub fn subtree(&self, root: FileNodeId) -> Vec<FileNodeId> {
        let mut out = vec![root];
        let mut seen: HashSet<FileNodeId> = out.iter().copied().collect();
        let mut at = 0;
        while let Some(id) = out.get(at).copied() {
            at = at.saturating_add(1);
            for child in self.children.get(&Some(id)).into_iter().flatten() {
                if seen.insert(*child) {
                    out.push(*child);
                }
            }
        }
        out
    }

    /// The levels of folders from `id` down to its deepest node, itself included.
    pub fn height(&self, id: FileNodeId) -> usize {
        self.subtree(id)
            .into_iter()
            .map(|n| {
                self.chain(n)
                    .iter()
                    .position(|m| m.id == id)
                    .map_or(1, |p| p.saturating_add(1))
            })
            .max()
            .unwrap_or(1)
    }

    /// The share, active or being made, whose folder this node is.
    pub fn share_at(&self, id: FileNodeId) -> Option<&'a FolderShare> {
        self.shares.iter().find(|s| s.node == id)
    }

    /// The container whose ring covers the node: that of the nearest active shared
    /// folder at or above it. None for a person's own files.
    pub fn ring_of(&self, id: FileNodeId) -> Option<AccountId> {
        self.chain(id)
            .iter()
            .find_map(|n| self.share_at(n.id).filter(|s| s.active))
            .map(|s| s.container)
    }

    /// Whether a shared folder, or one being made, is at or above the node.
    pub fn under_share(&self, id: FileNodeId) -> bool {
        self.chain(id).iter().any(|n| self.share_at(n.id).is_some())
    }

    /// Whether a shared folder, or one being made, is the node or lies under it.
    pub fn holds_share(&self, id: FileNodeId) -> bool {
        self.subtree(id)
            .into_iter()
            .any(|n| self.share_at(n).is_some())
    }
}

#[cfg(test)]
mod tests {
    use openworkplace_types::ObjectId;

    use super::*;

    fn node(id: i64, parent: Option<i64>, trashed: bool) -> FileNodeRow {
        FileNodeRow {
            id: FileNodeId(id),
            parent: parent.map(FileNodeId),
            directory: true,
            version: None,
            name_object: ObjectId([0; 16]),
            name: Vec::new(),
            trashed: trashed.then_some(1),
            created: 0,
            modified: 0,
        }
    }

    #[test]
    fn trash_and_sharing_reach_down_the_tree() {
        let rows = FileTree {
            state: 1,
            nodes: vec![
                node(1, None, false),
                node(2, Some(1), false),
                node(3, Some(2), true),
                node(4, Some(3), false),
                node(5, None, false),
            ],
            shares: vec![FolderShare {
                container: AccountId([9; 16]),
                owner: AccountId([1; 16]),
                node: FileNodeId(2),
                owner_did: "did".into(),
                active: true,
            }],
        };
        let t = Tree::new(&rows);
        let id = FileNodeId;
        assert!(t.in_trash(id(4)) && t.in_trash(id(3)) && !t.in_trash(id(2)));
        assert!(t.within(id(4), id(2)) && !t.within(id(1), id(2)));
        assert_eq!(t.subtree(id(2)), [id(2), id(3), id(4)]);
        assert_eq!(t.height(id(1)), 4);
        assert_eq!(t.ring_of(id(4)), Some(AccountId([9; 16])));
        assert_eq!(t.ring_of(id(1)), None);
        assert!(t.under_share(id(4)) && !t.under_share(id(1)));
        assert!(t.holds_share(id(1)) && !t.holds_share(id(3)) && !t.holds_share(id(5)));
    }

    #[test]
    fn a_loop_ends() {
        let rows = FileTree {
            state: 0,
            nodes: vec![node(1, Some(2), false), node(2, Some(1), false)],
            shares: Vec::new(),
        };
        let t = Tree::new(&rows);
        assert!(t.chain(FileNodeId(1)).len() <= MAX_DEPTH + 1);
        assert_eq!(t.subtree(FileNodeId(1)).len(), 2);
    }
}
