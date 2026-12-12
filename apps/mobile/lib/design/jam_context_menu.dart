import 'package:material_ui/material_ui.dart';

import 'jam_style.dart';

Future<T?> showJamMenu<T>(
  BuildContext context,
  Offset point,
  List<PopupMenuEntry<T>> items,
) {
  final overlay = Overlay.of(context).context.findRenderObject()! as RenderBox;
  return showMenu<T>(
    context: context,
    position: RelativeRect.fromSize(
      overlay.globalToLocal(point) & Size.zero,
      overlay.size,
    ),
    items: items,
  );
}

/// One set of actions serves touch, mouse, and the accessible overflow button.
class JamContextMenu<T> extends StatelessWidget {
  const JamContextMenu({
    super.key,
    required this.label,
    required this.items,
    required this.onSelected,
    required this.child,
  });
  final String label;
  final List<PopupMenuEntry<T>> items;
  final ValueChanged<T> onSelected;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    Future<void> show(Offset point) async {
      final result = await showJamMenu(context, point, items);
      if (context.mounted && result != null) onSelected(result);
    }

    return Row(
      children: [
        Expanded(
          child: GestureDetector(
            onSecondaryTapUp: (details) => show(details.globalPosition),
            onLongPressStart: (details) => show(details.globalPosition),
            child: child,
          ),
        ),
        Builder(
          builder: (button) => JamIconButton(
            label: label,
            icon: const Icon(Icons.more_horiz, size: 18),
            onPressed: () {
              final box = button.findRenderObject()! as RenderBox;
              show(box.localToGlobal(Offset(0, box.size.height)));
            },
          ),
        ),
      ],
    );
  }
}
