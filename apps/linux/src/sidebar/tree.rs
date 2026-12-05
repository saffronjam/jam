use super::{Row, display_name};
use gtk::prelude::*;
use jam_core::State;
use std::collections::{HashMap, HashSet};

const INDENT: i32 = 35;
const STATUS_LEADING: i32 = 5;
const ICON_PADDING: i32 = 8;

fn icon_leading(depth: usize) -> i32 {
    STATUS_LEADING + 22 + depth as i32 * INDENT
}

struct Entry<'a> {
    id: &'a str,
    parent: Option<&'a str>,
    name: &'a str,
    branch: Option<&'a str>,
    coordinator: Option<&'a str>,
}

pub(super) fn append_rows(
    rows: &mut Vec<Row>,
    state: &State,
    endpoint: &str,
    pending: &[crate::creation::PendingRow],
) {
    let live = state
        .workspaces
        .iter()
        // A broadcast can arrive before the create reply. Keep displaying the
        // proposed row until the receipt resolves its final name and identity.
        .filter(|w| {
            jam_client::endpoint::of(&w.id) == endpoint && !pending.iter().any(|p| p.id == w.id)
        })
        .map(|w| Entry {
            id: &w.id,
            parent: w.parent.as_deref(),
            name: display_name(w),
            branch: match &w.context {
                Some(ctx) if w.parent.is_none() || ctx.repository == w.repository => {
                    ctx.branch.as_deref()
                }
                _ => w.branch.as_deref(),
            },
            coordinator: crate::coordinator::pane(w),
        });
    let opening = pending
        .iter()
        .filter(|p| jam_client::endpoint::of(&p.id) == endpoint)
        .map(|p| Entry {
            id: &p.id,
            parent: p.parent.as_deref(),
            name: &p.name,
            branch: p.parent.as_ref().map(|_| p.name.as_str()),
            coordinator: None,
        });
    let entries: Vec<_> = live.chain(opening).collect();
    let mut children: HashMap<&str, Vec<&Entry>> = HashMap::new();
    for entry in &entries {
        if let Some(parent) = entry.parent {
            children.entry(parent).or_default().push(entry);
        }
    }
    let mut seen = HashSet::new();
    let roots = entries.iter().filter(|w| w.parent.is_none());
    // Also visit orphaned rows from older saved layouts.
    for workspace in roots.chain(&entries) {
        append_workspace(rows, workspace, &children, &mut seen, Vec::new());
    }
}

fn append_workspace<'a>(
    rows: &mut Vec<Row>,
    workspace: &Entry<'a>,
    children: &HashMap<&str, Vec<&Entry<'a>>>,
    seen: &mut HashSet<&'a str>,
    branches: Vec<bool>,
) {
    if !seen.insert(workspace.id) {
        return;
    }
    let worktrees = children
        .get(workspace.id)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let coordinator = workspace.coordinator;
    rows.push(Row {
        id: workspace.id.into(),
        name: workspace.name.into(),
        branch: workspace.branch.map(str::to_owned),
        coordinator: false,
        branches: branches.clone(),
        has_children: coordinator.is_some() || !worktrees.is_empty(),
    });
    if let Some(id) = coordinator {
        let mut path = branches.clone();
        path.push(!worktrees.is_empty());
        rows.push(Row {
            id: id.into(),
            name: "Coordinator".into(),
            branch: None,
            coordinator: true,
            branches: path,
            has_children: false,
        });
    }
    for (index, child) in worktrees.iter().enumerate() {
        let mut path = branches.clone();
        path.push(index + 1 < worktrees.len());
        append_workspace(rows, child, children, seen, path);
    }
}

pub(super) fn content(line: &gtk::Box, indicator: &gtk::Stack, row: &Row) -> gtk::Overlay {
    line.set_margin_start(icon_leading(row.branches.len()) - ICON_PADDING);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(line));
    indicator.set_halign(gtk::Align::Start);
    indicator.set_margin_start(STATUS_LEADING);
    overlay.add_overlay(indicator);
    if row.branches.is_empty() && !row.has_children {
        return overlay;
    }
    let guides = gtk::DrawingArea::builder()
        .can_target(false)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let branches = row.branches.clone();
    let has_children = row.has_children;
    guides.set_draw_func(move |area, cr, _, height| {
        let color = area.color();
        cr.set_source_rgba(
            color.red().into(),
            color.green().into(),
            color.blue().into(),
            0.35,
        );
        cr.set_line_width(1.);
        let middle = f64::from(height / 2) + 0.5;
        let trunk = |depth| f64::from(icon_leading(depth) + 8) + 0.5;
        for (depth, continues) in branches.iter().enumerate() {
            let direct = depth + 1 == branches.len();
            if direct || *continues {
                cr.move_to(trunk(depth), 0.);
                cr.line_to(
                    trunk(depth),
                    if *continues {
                        f64::from(height)
                    } else {
                        middle
                    },
                );
            }
            if direct {
                cr.move_to(trunk(depth), middle);
                cr.line_to(
                    f64::from(icon_leading(depth + 1) - ICON_PADDING - 2),
                    middle,
                );
            }
        }
        if has_children {
            cr.move_to(trunk(branches.len()), middle + 10.);
            cr.line_to(trunk(branches.len()), f64::from(height));
        }
        let _ = cr.stroke();
    });
    overlay.add_overlay(&guides);
    overlay
}
