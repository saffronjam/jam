import 'package:material_ui/material_ui.dart';

/// Animate insertions at the list so the rows below move with them. Entries
/// use server IDs and keep their positions across ordinary state refreshes.
class NavigationList extends StatefulWidget {
  const NavigationList({super.key, required this.children, this.padding});
  final List<Widget> children;
  final EdgeInsets? padding;

  @override
  State<NavigationList> createState() => _NavigationListState();
}

class _NavigationListState extends State<NavigationList> {
  final list = GlobalKey<AnimatedListState>();
  late final rows = [...widget.children];

  @override
  void didUpdateWidget(NavigationList oldWidget) {
    super.didUpdateWidget(oldWidget);
    final duration = MediaQuery.disableAnimationsOf(context)
        ? Duration.zero
        : const Duration(milliseconds: 150);
    final wanted = {for (final row in widget.children) row.key};
    void remove(int i) {
      final removed = rows.removeAt(i);
      list.currentState!.removeItem(
        i,
        (_, animation) => SizeTransition(
          sizeFactor: animation,
          child: IgnorePointer(child: removed),
        ),
        duration: duration,
      );
    }

    for (var i = rows.length - 1; i >= 0; i--) {
      if (!wanted.contains(rows[i].key)) remove(i);
    }
    for (var i = 0; i < widget.children.length; i++) {
      final row = widget.children[i];
      if (i < rows.length && rows[i].key == row.key) {
        rows[i] = row;
      } else {
        final previous = rows.indexWhere((r) => r.key == row.key, i);
        if (previous != -1) remove(previous);
        rows.insert(i, row);
        list.currentState!.insertItem(i, duration: duration);
      }
    }
  }

  @override
  Widget build(BuildContext context) => AnimatedList(
    key: list,
    initialItemCount: rows.length,
    padding: widget.padding,
    itemBuilder: (_, i, animation) =>
        SizeTransition(key: rows[i].key, sizeFactor: animation, child: rows[i]),
  );
}
