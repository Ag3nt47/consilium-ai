//! Literal binary-search-tree operations with explicit deletion convention.
use super::numbers;
use std::cmp::Ordering;

#[derive(Default)]
struct Tree(Option<Box<Node>>);
struct Node {
    key: i32,
    left: Tree,
    right: Tree,
}

impl Tree {
    fn insert(&mut self, key: i32) -> Option<()> {
        if let Some(node) = &mut self.0 {
            match key.cmp(&node.key) {
                Ordering::Less => node.left.insert(key),
                Ordering::Greater => node.right.insert(key),
                Ordering::Equal => None, // duplicate policy unspecified
            }
        } else {
            self.0 = Some(Box::new(Node {
                key,
                left: Tree::default(),
                right: Tree::default(),
            }));
            Some(())
        }
    }
    fn extreme(&self, min: bool) -> Option<i32> {
        let root = self.0.as_ref()?;
        let next = if min { &root.left } else { &root.right };
        Some(next.extreme(min).unwrap_or(root.key))
    }
    fn delete(&mut self, key: i32, successor: bool) -> Option<()> {
        let root = self.0.as_mut()?;
        match key.cmp(&root.key) {
            Ordering::Less => root.left.delete(key, successor),
            Ordering::Greater => root.right.delete(key, successor),
            Ordering::Equal => {
                if root.left.0.is_none() {
                    self.0 = root.right.0.take();
                } else if root.right.0.is_none() {
                    self.0 = root.left.0.take();
                } else {
                    let branch = if successor {
                        &mut root.right
                    } else {
                        &mut root.left
                    };
                    root.key = branch.extreme(successor)?;
                    branch.delete(root.key, successor)?;
                }
                Some(())
            }
        }
    }
    fn visit(&self, order: &str, out: &mut Vec<i32>) {
        if let Some(node) = &self.0 {
            if order == "preorder" {
                out.push(node.key);
            }
            node.left.visit(order, out);
            if order == "inorder" {
                out.push(node.key);
            }
            node.right.visit(order, out);
            if order == "postorder" {
                out.push(node.key);
            }
        }
    }
}

pub(super) fn solve(intro: &str, lines: &[&str]) -> Option<String> {
    let h = rule!(
        r"(?:an? |the )?(?:binary search tree|bst) (?:starts empty|is ",
        r"initially empty)\. ",
        r"what (?:keys|values) (?:does (?:this|the) ",
        r"(?:test|code|program|snippet) print|are printed)(?:,? in ",
        r"order)?\? ",
        r"(?:give|use|return|output) (?:just |only )?(?:a )?json ",
        r"array(?: only)?\. ",
        r"(?:insert |put )?smaller keys (?:to the )?left and larger ",
        r"keys (?:to the )?right\. ",
        r"(?:for a deletion with two children, replace the key with its ",
        r"|when deleting a node with two children, use (?:the |its )?)",
        r"(?:in-?order )?(successor|predecessor)(?: and remove that ",
        r"(successor|predecessor) from its old position)?"
    )
    .captures(intro)?;
    if h.get(2).is_some_and(|s| s.as_str() != &h[1]) {
        return None;
    }
    let successor = h[1].eq_ignore_ascii_case("successor");
    let (visit, changes) = lines.split_last()?;
    let order = visit
        .trim()
        .strip_prefix("print_")?
        .strip_suffix("(root)")?;
    if !matches!(order, "preorder" | "inorder" | "postorder") {
        return None;
    }
    let mut tree = Tree::default();
    let mut insertions = 0;
    for line in changes {
        let (op, keys) = if let Some(c) =
            rule!(r"for ([a-z_]+) in (\[[0-9, -]+\]): *(insert|delete)\(([a-z_]+)\)").captures(line)
        {
            if c[1] != c[4] {
                return None;
            }
            (c.get(3)?.as_str(), numbers(&c[2])?)
        } else {
            let (op, key) = line.split_once('(')?;
            (op, vec![key.strip_suffix(')')?.parse().ok()?])
        };
        for key in keys {
            match op {
                "insert" if insertions < 64 => {
                    insertions += 1;
                    tree.insert(key)?;
                }
                "delete" => tree.delete(key, successor)?,
                _ => return None,
            }
        }
    }
    let mut result = Vec::new();
    tree.visit(order, &mut result);
    Some(format!("{result:?}"))
}

#[test]
fn alternative_replacements_and_traversals() {
    let intro="A BST starts empty. What values are printed? Give only a JSON array. Put smaller keys left and larger keys right. When deleting a node with two children, use its predecessor";
    let mut ops = [
        "for value in [6,3,1,5,9,10]: insert(value)",
        "delete(6)",
        "print_preorder(root)",
    ];
    assert_eq!(solve(intro, &ops).as_deref(), Some("[5, 3, 1, 9, 10]"));
    assert_eq!(
        solve(&intro.replace("predecessor", "successor"), &ops).as_deref(),
        Some("[9, 3, 1, 5, 10]")
    );
    ops[2] = "print_postorder(root)";
    assert_eq!(solve(intro, &ops).as_deref(), Some("[1, 3, 10, 9, 5]"));
    ops[1] = "insert(3)";
    assert!(solve(intro, &ops).is_none());
}
