class PaneTab {
  PaneTab(this.id, this.name, this.panes, this.tint);
  final String id, name;
  final List<String> panes;
  final String? tint;

  factory PaneTab.from(Map row) {
    final panes = <String>[];
    void visit(Object? node) {
      if (node is! Map) return;
      if (node['Leaf'] case final String id) {
        panes.add(id);
      } else if (node['Split'] case final Map split) {
        visit(split['a']);
        visit(split['b']);
      }
    }

    visit(row['root']);
    return PaneTab(row['id'], row['name'], panes, row['tint']);
  }
}

class Workspace {
  Workspace(Map row)
    : id = row['id'],
      name = row['name'],
      path = row['path'],
      branch = row['branch'],
      parent = row['parent'],
      gitPath = _gitPath(row),
      tint = row['tint'],
      activePane = row['active_pane'],
      coordinator = row['coordinator']?['pane'],
      tabs = [for (final tab in row['tabs']) PaneTab.from(tab)];
  final String id, name, path;
  final String? branch, parent, tint, activePane, coordinator, gitPath;

  static String? _gitPath(Map row) {
    final context = row['context'];
    final repo = row['parent'] == null && context is Map ? context : row;
    return repo['repository'] == null ? null : repo['path'] as String?;
  }

  final List<PaneTab> tabs;
}

typedef DiffStats = ({int added, int removed});

enum WorkspaceActivity {
  stopped('Stopped'),
  unknown('No pending activity'),
  idle('No pending activity'),
  done('Done'),
  working('Working'),
  blocked('Needs attention'),
  error('Error');

  const WorkspaceActivity(this.label);
  final String label;
}

class Inventory {
  Inventory(Map state)
    : workspaces = [for (final w in state['workspaces']) Workspace(w)],
      panes = {for (final p in state['panes']) p['id'] as String: p as Map};
  final List<Workspace> workspaces;
  final Map<String, Map> panes;

  WorkspaceActivity activity(Iterable<String> ids) {
    WorkspaceActivity? highest;
    for (final id in ids) {
      final p = panes[id];
      if (p == null ||
          (p['agent_role'] == null && p['agent_provider'] == null)) {
        continue;
      }
      final state = p['exited'] == true
          ? WorkspaceActivity.stopped
          : WorkspaceActivity.values
                    .where((s) => s.name == p['status'])
                    .firstOrNull ??
                WorkspaceActivity.unknown;
      if (highest == null || state.index > highest.index) highest = state;
    }
    return highest ?? WorkspaceActivity.unknown;
  }

  Iterable<(Workspace, int)> get ordered sync* {
    final seen = <String>{};
    final ids = workspaces.map((w) => w.id).toSet();
    Iterable<(Workspace, int)> descendants(Workspace w, int depth) sync* {
      if (!seen.add(w.id)) return;
      yield (w, depth);
      for (final child in workspaces.where((e) => e.parent == w.id)) {
        yield* descendants(child, depth + 1);
      }
    }

    for (final w in workspaces.where((w) => !ids.contains(w.parent))) {
      yield* descendants(w, 0);
    }
    for (final w in workspaces.where((w) => !seen.contains(w.id))) {
      yield* descendants(w, 0);
    }
  }
}
