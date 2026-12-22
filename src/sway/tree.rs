//! Read-only queries over the Sway window tree.
use swayipc::{Node, NodeType};

fn children(node: &Node) -> impl Iterator<Item = &Node> {
    node.nodes.iter().chain(&node.floating_nodes)
}

pub(super) fn class(node: &Node) -> Option<&str> {
    node.window_properties
        .as_ref()
        .and_then(|p| p.class.as_deref())
}

/// List application windows with the workspace that contains them.
pub(super) fn windows(root: &Node) -> Vec<(&str, &Node)> {
    let mut result = Vec::new();
    collect(root, None, &mut result);
    result
}

fn collect<'a>(node: &'a Node, workspace: Option<&'a str>, result: &mut Vec<(&'a str, &'a Node)>) {
    let workspace = if node.node_type == NodeType::Workspace {
        node.name.as_deref()
    } else {
        workspace
    };
    if let Some(name) = workspace
        && (node.pid.is_some() || node.window.is_some() || node.app_id.is_some())
        && node.app_id.as_deref() != Some("org.kofuk.NitrogenLauncher")
        && node.nodes.is_empty()
        && node.floating_nodes.is_empty()
    {
        result.push((name, node));
    }
    for child in children(node) {
        collect(child, workspace, result);
    }
}

/// Find the position in `ids` of the window that had focus last.
// Sway keeps a focus stack for each container, including inactive workspaces.
pub(super) fn last_window(node: &Node, ids: &[i64]) -> Option<usize> {
    if let Some(index) = ids.iter().position(|id| *id == node.id) {
        return Some(index);
    }
    node.focus.iter().find_map(|id| {
        children(node)
            .find(|child| child.id == *id)
            .and_then(|child| last_window(child, ids))
    })
}

pub(super) fn window_title(node: &Node) -> String {
    [node.name.as_deref(), node.app_id.as_deref(), class(node)]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("#{}", node.id))
}

/// Find the container covering `workspace`, including one that is fullscreen on every output.
pub(super) fn fullscreen_window(root: &Node, workspace: &str) -> Option<i64> {
    find_fullscreen(root, workspace, false)
}

fn find_fullscreen(node: &Node, workspace: &str, inside: bool) -> Option<i64> {
    let inside = inside
        || (node.node_type == NodeType::Workspace && node.name.as_deref() == Some(workspace));
    if node.node_type != NodeType::Workspace
        && (node.fullscreen_mode == Some(2) || (inside && node.fullscreen_mode == Some(1)))
    {
        return Some(node.id);
    }
    children(node).find_map(|child| find_fullscreen(child, workspace, inside))
}

#[test]
fn finds_windows_focus_and_fullscreen_per_workspace() {
    use super::testing::{node, window};
    use serde_json::json;
    let mut game = window(
        12,
        json!({ "name": " ", "app_id": "game", "fullscreen_mode": 1 }),
    );
    game["type"] = json!("floating_con");
    let root = node(json!({ "id": 0, "type": "root", "nodes": [
        node(json!({ "id": 1, "type": "workspace", "name": "HOME", "nodes": [
            window(10, json!({ "app_id": "org.kofuk.NitrogenLauncher" })),
        ]})),
        node(json!({ "id": 2, "type": "workspace", "name": "APP:1", "focus": [12, 11],
            "nodes": [window(11, json!({ "name": "Store" }))], "floating_nodes": [game] })),
    ], "focus": [1, 2] }));
    let root: Node = serde_json::from_value(root).unwrap();
    let found = windows(&root);
    let ids: Vec<_> = found.iter().map(|(name, n)| (*name, n.id)).collect();
    assert_eq!(ids, [("APP:1", 11), ("APP:1", 12)]);
    assert_eq!(window_title(found[0].1), "Store");
    assert_eq!(window_title(found[1].1), "game");
    assert_eq!(last_window(&root, &[11, 12]), Some(1));
    assert_eq!(last_window(&root, &[11]), Some(0));
    assert_eq!(fullscreen_window(&root, "APP:1"), Some(12));
    assert_eq!(fullscreen_window(&root, "HOME"), None);
}
