//! Groups flat Redis keys into a folder tree split on a delimiter (default `:`).
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Default, PartialEq)]
pub struct Node {
    pub children: BTreeMap<String, Node>,
    /// Full key when this node is itself a key.
    pub key: Option<String>,
}

impl Node {
    /// Number of keys in this subtree.
    pub fn count(&self) -> usize {
        self.key.is_some() as usize + self.children.values().map(Node::count).sum::<usize>()
    }
}

pub fn build<'a>(keys: impl IntoIterator<Item = &'a str>, delim: &str) -> Node {
    let mut root = Node::default();
    for k in keys {
        let mut n = &mut root;
        for part in k.split(delim) {
            n = n.children.entry(part.to_string()).or_default();
        }
        n.key = Some(k.to_string());
    }
    root
}

/// One visible line of the tree.
#[derive(Debug, PartialEq)]
pub struct Row {
    pub depth: usize,
    pub label: String,
    /// Folder path (`user`, `user:eu`), used as the expand/collapse id.
    pub path: String,
    pub key: Option<String>,
    pub folder: bool,
    pub count: usize,
}

/// Visible rows, descending only into folders whose path is in `expanded`.
pub fn flatten(root: &Node, delim: &str, expanded: &HashSet<String>) -> Vec<Row> {
    fn rec(n: &Node, prefix: &str, depth: usize, delim: &str, ex: &HashSet<String>, out: &mut Vec<Row>) {
        for (name, c) in &n.children {
            let path = if prefix.is_empty() { name.clone() } else { format!("{prefix}{delim}{name}") };
            let folder = !c.children.is_empty();
            out.push(Row { depth, label: name.clone(), path: path.clone(), key: c.key.clone(), folder, count: c.count() });
            if folder && ex.contains(&path) {
                rec(c, &path, depth + 1, delim, ex, out);
            }
        }
    }
    let mut out = Vec::new();
    rec(root, "", 0, delim, expanded, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_by_delimiter() {
        let t = build(["user:1", "user:2", "queue"], ":");
        assert_eq!(t.children.len(), 2);
        let user = &t.children["user"];
        assert!(user.key.is_none());
        assert_eq!(user.count(), 2);
        assert_eq!(user.children["1"].key.as_deref(), Some("user:1"));
        assert_eq!(t.children["queue"].key.as_deref(), Some("queue"));
    }

    #[test]
    fn key_can_also_be_a_folder() {
        let t = build(["a", "a:b"], ":");
        assert_eq!(t.children["a"].key.as_deref(), Some("a"));
        assert_eq!(t.children["a"].count(), 2);
    }

    #[test]
    fn flatten_respects_expanded() {
        let t = build(["user:1", "user:2", "queue"], ":");
        let closed = flatten(&t, ":", &HashSet::new());
        assert_eq!(closed.len(), 2);
        let open = flatten(&t, ":", &HashSet::from(["user".to_string()]));
        let labels: Vec<_> = open.iter().map(|r| (r.depth, r.label.as_str())).collect();
        assert_eq!(labels, [(0, "queue"), (0, "user"), (1, "1"), (1, "2")]);
    }
}

#[cfg(test)]
mod bench {
    use super::*;
    #[test]
    #[ignore]
    fn tree_build_cost() {
        let keys: Vec<String> = (0..2000).map(|i| format!("app:{}:user:{}:session:{}", i % 20, i % 300, i)).collect();
        let t = std::time::Instant::now();
        for _ in 0..50 {
            let tree = build(keys.iter().map(|k| k.as_str()), ":");
            let ex: HashSet<String> = (0..20).map(|i| format!("app:{i}")).chain(["app".to_string()]).collect();
            std::hint::black_box(flatten(&tree, ":", &ex));
        }
        eprintln!("build+flatten 2000 keys: {:?} per render", t.elapsed() / 50);
    }
}
