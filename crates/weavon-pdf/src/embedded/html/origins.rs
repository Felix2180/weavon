//! The paths of the prepared tree in the caller's tree.

use std::collections::BTreeMap;

use weavon_core::NodePath;

enum Origin {
    /// A node that the step moved. The nodes inside it keep their places.
    Moved(NodePath),
    /// A node that the step made from the raw node at this path, which is
    /// also the origin of each node inside it.
    Generated(NodePath),
}

/// The origin of each node that the step moved or made, by prepared path.
#[derive(Default)]
pub(super) struct Origins(BTreeMap<NodePath, Origin>);

impl Origins {
    pub(super) fn moved(&mut self, prepared: NodePath, original: NodePath) {
        self.0.insert(prepared, Origin::Moved(original));
    }

    pub(super) fn generated(&mut self, prepared: NodePath, original: NodePath) {
        self.0.insert(prepared, Origin::Generated(original));
    }

    /// Returns the path in the caller's tree of the node at `path`. The
    /// nearest recorded ancestor decides. A path without one is the same
    /// in both trees.
    pub(super) fn original(&self, path: &NodePath) -> NodePath {
        let indices = path.indices();
        for length in (1..=indices.len()).rev() {
            let (head, tail) = indices.split_at(length);
            match self.0.get(&NodePath::from_indices(head.iter().copied())) {
                Some(Origin::Moved(original)) => {
                    return tail.iter().fold(original.clone(), |path, i| path.child(*i));
                }
                Some(Origin::Generated(original)) => return original.clone(),
                None => {}
            }
        }
        path.clone()
    }
}
