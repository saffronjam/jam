use super::Row;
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
    repository: &'a str,
    main_path: &'a str,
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
            name: &w.name,
            branch: match &w.context {
                Some(ctx) if w.parent.is_none() || ctx.repository == w.repository => {
                    ctx.branch.as_deref()
                }
                _ => w.branch.as_deref(),
            },
            coordinator: crate::coordinator::pane(w),
            repository: w.repository.as_deref().unwrap_or(&w.path),
            main_path: w.main_path.as_deref().unwrap_or(&w.path),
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
            repository: p
                .parent
                .as_deref()
                .and_then(|id| state.workspaces.iter().find(|w| w.id == id))
                .and_then(|w| {
                    w.context
                        .as_ref()
                        .and_then(|c| c.repository.as_deref())
                        .or(w.repository.as_deref())
                })
                .unwrap_or(&p.name),
            main_path: &p.name,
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
        expanded: true,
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
            expanded: true,
        });
    }
    let mut groups = Vec::<(&str, Vec<&Entry>)>::new();
    for &w in worktrees {
        if let Some((_, group)) = groups.iter_mut().find(|(repo, _)| *repo == w.repository) {
            group.push(w);
        } else {
            groups.push((w.repository, vec![w]));
        }
    }
    if groups.len() > 1 {
        for (index, (repository, group)) in groups.iter().enumerate() {
            let mut path = branches.clone();
            path.push(index + 1 < groups.len());
            let main = std::path::Path::new(group[0].main_path);
            rows.push(Row {
                id: format!("repository:{}:{repository}", workspace.id),
                name: main
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(group[0].main_path)
                    .into(),
                branch: None,
                coordinator: false,
                branches: path.clone(),
                has_children: true,
                expanded: true,
            });
            for (i, child) in group.iter().enumerate() {
                let mut child_path = path.clone();
                child_path.push(i + 1 < group.len());
                append_workspace(rows, child, children, seen, child_path);
            }
        }
        return;
    }
    for (index, child) in worktrees.iter().enumerate() {
        let mut path = branches.clone();
        path.push(index + 1 < worktrees.len());
        append_workspace(rows, child, children, seen, path);
    }
}

pub(super) fn content(line: &gtk::Box, indicator: &gtk::Stack, row: &Row) -> gtk::Overlay {
    let band = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    band.add_css_class("jam-workspace-band");
    band.set_margin_start(icon_leading(0) - ICON_PADDING);
    line.set_margin_start(icon_leading(row.branches.len()) - icon_leading(0));
    line.set_hexpand(true);
    band.append(line);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&band));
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
    let has_children = row.has_children && row.expanded;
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
