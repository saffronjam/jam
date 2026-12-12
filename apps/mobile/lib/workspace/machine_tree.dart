import "package:flutter/foundation.dart" show listEquals;
import 'package:material_ui/material_ui.dart';

import '../connection/target.dart';
import '../design/jam_style.dart';
import 'inventory.dart';
import 'navigation_list.dart';
import 'workspace_menu.dart';

const _treeIndent = 35.0;
double _rowStart(int depth) => 2 + depth * _treeIndent;

class MachineTree extends StatelessWidget {
  const MachineTree({
    super.key,
    required this.active,
    required this.inventory,
    required this.showMachines,
    required this.collapsed,
    required this.workspace,
    required this.coordinator,
    required this.onWorkspace,
    required this.changeWorkspace,
    required this.onToggle,
    required this.appearance,
    required this.usage,
    this.diffStats = const {},
  });
  final Target active;
  final Inventory inventory;
  final String? workspace;
  final bool coordinator;
  final VoidCallback showMachines;
  final Set<String> collapsed;
  final void Function(Workspace, bool) onWorkspace;
  final ChangeWorkspace changeWorkspace;
  final ValueChanged<String> onToggle;
  final VoidCallback appearance;
  final VoidCallback? usage;
  final Map<String, DiffStats> diffStats;

  @override
  Widget build(BuildContext context) {
    final c = Theme.of(context).colorScheme;
    final rows = _workspaceRows(context, inventory);
    final header = Row(
      children: [
        JamIconButton(
          label: 'Choose machine',
          onPressed: showMachines,
          icon: const Icon(Icons.arrow_back),
        ),
        Expanded(
          child: Text(
            active.name,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(fontSize: 19, fontWeight: FontWeight.w600),
          ),
        ),
        JamIconButton(
          label: 'Usage',
          onPressed: usage,
          icon: const Icon(Icons.bar_chart_rounded, size: 20),
        ),
        JamIconButton(
          label: 'Appearance',
          onPressed: appearance,
          icon: const JamGlyph('settings'),
        ),
      ],
    );
    const heading = Padding(
      padding: EdgeInsets.fromLTRB(16, 16, 16, 6),
      child: _SectionLabel('Workspaces'),
    );
    final workspaces = <Widget>[
      if (rows.isEmpty)
        Padding(
          key: const ValueKey('empty'),
          padding: const EdgeInsets.all(8),
          child: Text(
            'No workspaces on this machine',
            style: TextStyle(color: c.onSurfaceVariant),
          ),
        )
      else
        ...rows,
    ];
    const inset = EdgeInsets.fromLTRB(8, 0, 8, 6);
    return Material(
      color: Theme.of(context).scaffoldBackgroundColor,
      child: SafeArea(
        child: LayoutBuilder(
          builder: (context, bounds) {
            if (bounds.maxHeight <
                250 * MediaQuery.textScalerOf(context).scale(14) / 14) {
              return ListView(
                padding: inset,
                children: [header, const Divider(), heading, ...workspaces],
              );
            }
            return Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                header,
                const Divider(),
                heading,
                Expanded(
                  child: NavigationList(
                    key: ValueKey(active.id),
                    padding: inset,
                    children: workspaces,
                  ),
                ),
              ],
            );
          },
        ),
      ),
    );
  }

  List<Widget> _workspaceRows(BuildContext context, Inventory inv) {
    final c = Theme.of(context).colorScheme;
    // Reserve room for the name and actions on narrow phones.
    final maxDepth = ((MediaQuery.sizeOf(context).width - 210) / _treeIndent)
        .floor()
        .clamp(1, 4);
    // Keep the daemon's ordering. Append a dedicated coordinator as a child of its owner.
    final entries = <(Workspace, bool, int)>[];
    final parents = inv.workspaces.map((w) => w.parent).toSet();
    int? hiddenBelow;
    for (final (w, depth) in inv.ordered) {
      if (hiddenBelow != null && depth > hiddenBelow) continue;
      hiddenBelow = null;
      entries.add((w, false, depth));
      if (collapsed.contains(w.id)) {
        hiddenBelow = depth;
        continue;
      }
      if (w.coordinator != null && inv.panes.containsKey(w.coordinator)) {
        entries.add((w, true, depth + 1));
      }
    }
    final result = <Widget>[];
    final rails = <bool>[];
    // Walk backwards to determine where sibling branches continue.
    for (var i = entries.length - 1; i >= 0; i--) {
      final (w, coord, depth) = entries[i];
      while (rails.length <= depth) {
        rails.add(false);
      }
      rails.removeRange(depth + 1, rails.length);
      final last = !rails[depth];
      final levels = [
        for (var d = 1; d < depth.clamp(0, maxDepth); d++) rails[d],
        if (depth > 0) !last,
      ];
      rails[depth] = true;
      final selected = workspace == w.id && coordinator == coord;
      final canCollapse =
          !coord &&
          (parents.contains(w.id) || inv.panes.containsKey(w.coordinator));
      final status = inv.activity(
        coord ? [w.coordinator!] : w.tabs.expand((t) => t.panes),
      );
      final color = jamTint(w.tint) ?? c.onSurfaceVariant;
      final counts = coord ? null : diffStats[w.gitPath];
      final row = Container(
        constraints: const BoxConstraints(minHeight: 48),
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 6),
        child: Row(
          children: [
            if (coord)
              Icon(Icons.terminal, size: 17, color: c.onSurfaceVariant)
            else if (depth > 0)
              JamGlyph('branch', color: color, size: 16)
            else
              Icon(Icons.folder_outlined, size: 18, color: color),
            const SizedBox(width: 10),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  LayoutBuilder(
                    builder: (context, bounds) => Row(
                      children: [
                        Expanded(
                          child: Text(
                            coord ? 'Coordinator' : w.name,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(
                              fontSize: 15,
                              color: c.onSurface,
                              fontWeight: selected
                                  ? FontWeight.w600
                                  : FontWeight.w400,
                            ),
                          ),
                        ),
                        if (counts != null &&
                            bounds.maxWidth >= 72 &&
                            (counts.added != 0 || counts.removed != 0))
                          ConstrainedBox(
                            constraints: BoxConstraints(
                              maxWidth: bounds.maxWidth * .55,
                            ),
                            child: FittedBox(
                              fit: BoxFit.scaleDown,
                              alignment: Alignment.centerRight,
                              child: _DiffCounts(counts),
                            ),
                          ),
                      ],
                    ),
                  ),
                  if (!coord)
                    Text(
                      w.branch ?? w.path,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                        fontFamily: terminalFace,
                        fontSize: 12,
                        color: c.onSurfaceVariant,
                      ),
                    ),
                ],
              ),
            ),
          ],
        ),
      );
      result.add(
        Semantics(
          key: ValueKey((w.id, coord)),
          selected: selected,
          child: Row(
            children: [
              _Signal(status),
              Expanded(
                child: CustomPaint(
                  foregroundPainter: _Branches(
                    levels,
                    c.onSurface.withValues(alpha: .35),
                    stem:
                        canCollapse &&
                        !collapsed.contains(w.id) &&
                        depth < maxDepth,
                  ),
                  child: Padding(
                    padding: EdgeInsets.only(left: _rowStart(levels.length)),
                    child: Material(
                      color: selected
                          ? Theme.of(context).listTileTheme.selectedTileColor
                          : Colors.transparent,
                      borderRadius: BorderRadius.circular(7),
                      child: InkWell(
                        borderRadius: BorderRadius.circular(7),
                        hoverColor: selected
                            ? Colors.transparent
                            : c.onSurface.withValues(alpha: .055),
                        onTap: () => onWorkspace(w, coord),
                        child: Row(
                          children: [
                            Expanded(
                              child: coord
                                  ? row
                                  : WorkspaceMenu(
                                      workspace: w,
                                      open: () => onWorkspace(w, false),
                                      change: changeWorkspace,
                                      child: row,
                                    ),
                            ),
                            if (canCollapse)
                              JamIconButton(
                                label:
                                    '${collapsed.contains(w.id) ? "Expand" : "Collapse"} ${w.name}',
                                onPressed: () => onToggle(w.id),
                                icon: Icon(
                                  collapsed.contains(w.id)
                                      ? Icons.chevron_right
                                      : Icons.expand_more,
                                  size: 17,
                                ),
                              ),
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
      );
    }
    return result.reversed.toList();
  }
}

class _Signal extends StatelessWidget {
  const _Signal(this.status);
  final WorkspaceActivity status;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final dark = colors.brightness == Brightness.dark;
    final fill = switch (status) {
      WorkspaceActivity.done =>
        dark ? const Color(0xff86efac) : const Color(0xff20783e),
      WorkspaceActivity.blocked =>
        dark ? const Color(0xffffb454) : const Color(0xff935900),
      WorkspaceActivity.error => colors.error,
      _ => null,
    };
    return Semantics(
      image: true,
      container: true,
      label: status.label,
      excludeSemantics: true,
      child: SizedBox(
        width: 18,
        child: Center(
          child: status == WorkspaceActivity.working
              ? CircularProgressIndicator(
                  constraints: const BoxConstraints.tightFor(
                    width: 9,
                    height: 9,
                  ),
                  padding: EdgeInsets.zero,
                  strokeWidth: 1.5,
                  strokeCap: StrokeCap.round,
                  color: const Color(0xff4588dd),
                  value: MediaQuery.disableAnimationsOf(context) ? .73 : null,
                )
              : Container(
                  width: 6,
                  height: 6,
                  decoration: BoxDecoration(
                    shape: BoxShape.circle,
                    color: fill,
                    border: fill == null
                        ? Border.all(
                            color: colors.onSurface.withValues(alpha: .45),
                          )
                        : null,
                  ),
                ),
        ),
      ),
    );
  }
}

class _DiffCounts extends StatelessWidget {
  const _DiffCounts(this.stats);
  final DiffStats stats;

  String compact(int n) {
    if (n < 1000) return '$n';
    final millions = n >= 1000000;
    final value = n / (millions ? 1000000 : 1000);
    final digits = value
        .toStringAsFixed(value < 10 ? 1 : 0)
        .replaceFirst(RegExp(r'\.0$'), '');
    return '$digits${millions ? 'M' : 'K'}';
  }

  @override
  Widget build(BuildContext context) {
    final dark = Theme.of(context).brightness == Brightness.dark;
    const style = TextStyle(fontFamily: terminalFace, fontSize: 11);
    return Semantics(
      label: '${stats.added} additions, ${stats.removed} deletions',
      excludeSemantics: true,
      child: Padding(
        padding: const EdgeInsets.only(left: 5),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              '+${compact(stats.added)}',
              style: style.copyWith(
                color: dark ? const Color(0xff86efac) : const Color(0xff20783e),
              ),
            ),
            const SizedBox(width: 4),
            Text(
              '−${compact(stats.removed)}',
              style: style.copyWith(
                color: dark ? const Color(0xffff957e) : const Color(0xffa32e20),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _Branches extends CustomPainter {
  _Branches(this.continues, this.color, {required this.stem});
  final List<bool> continues;
  final Color color;
  final bool stem;
  @override
  void paint(Canvas canvas, Size size) {
    final paint = Paint()
      ..color = color
      ..strokeWidth = 1;
    final count = continues.length;
    final mid = (size.height / 2).floor() + .5;
    double trunk(int level) => _rowStart(level) + 16.5;
    for (var i = 0; i < count; i++) {
      final x = trunk(i);
      if (i == count - 1) {
        canvas.drawLine(
          Offset(x, 0),
          Offset(x, continues.last ? size.height : mid),
          paint,
        );
        canvas.drawLine(
          Offset(x, mid),
          Offset(_rowStart(i + 1) - 2, mid),
          paint,
        );
      } else if (continues[i]) {
        canvas.drawLine(Offset(x, 0), Offset(x, size.height), paint);
      }
    }
    if (stem) {
      final x = trunk(count);
      canvas.drawLine(Offset(x, mid + 10), Offset(x, size.height), paint);
    }
  }

  @override
  bool shouldRepaint(_Branches old) =>
      stem != old.stem ||
      color != old.color ||
      !listEquals(continues, old.continues);
}

class _SectionLabel extends StatelessWidget {
  const _SectionLabel(this.label);
  final String label;
  @override
  Widget build(BuildContext context) => Semantics(
    header: true,
    child: Text(
      label.toUpperCase(),
      style: TextStyle(
        fontSize: 12,
        color: Theme.of(context).colorScheme.onSurfaceVariant,
        letterSpacing: .35,
      ),
    ),
  );
}
