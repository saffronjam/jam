import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../design/jam_dialog.dart';
import '../design/jam_context_menu.dart';
import '../design/jam_style.dart';
import 'inventory.dart';

enum WorkspaceChange { rename, tint }

typedef ChangeWorkspace = Future<void> Function(
  Workspace,
  WorkspaceChange,
  String,
);

class WorkspaceMenu extends StatelessWidget {
  const WorkspaceMenu({
    super.key,
    required this.workspace,
    required this.open,
    required this.change,
    required this.child,
  });
  final Workspace workspace;
  final VoidCallback open;
  final ChangeWorkspace change;
  final Widget child;

  Future<void> _select(BuildContext context, String action) async {
    if (action == 'open') {
      open();
      return;
    }
    if (action == 'path') {
      await Clipboard.setData(ClipboardData(text: workspace.path));
      return;
    }
    final rename = action == 'rename';
    final value = await showDialog<String>(
      context: context,
      builder: (ctx) =>
          rename ? _RenameDialog(workspace.name) : _TintDialog(workspace.tint),
    );
    if (value == null || !context.mounted) return;
    try {
      await change(
        workspace,
        rename ? WorkspaceChange.rename : WorkspaceChange.tint,
        value,
      );
    } catch (_) {
      if (!context.mounted) return;
      await showDialog<void>(
        context: context,
        builder: (ctx) => JamDialog(
          title: 'Couldn’t update workspace',
          body: const Text('Check the machine connection and try again.'),
          actions: [JamSecondaryButton('Close', () => Navigator.pop(ctx))],
        ),
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    return JamContextMenu<String>(
      items: const [
        PopupMenuItem(value: 'open', child: Text('Open terminal')),
        PopupMenuDivider(height: 1),
        PopupMenuItem(value: 'rename', child: Text('Rename…')),
        PopupMenuItem(value: 'tint', child: Text('Tint…')),
        PopupMenuDivider(height: 1),
        PopupMenuItem(value: 'path', child: Text('Copy path')),
      ],
      label: 'Workspace actions for ${workspace.name}',
      onSelected: (action) => _select(context, action),
      child: child,
    );
  }
}

class _RenameDialog extends StatefulWidget {
  const _RenameDialog(this.name);
  final String name;
  @override
  State<_RenameDialog> createState() => _RenameDialogState();
}

class _RenameDialogState extends State<_RenameDialog> {
  late final entry = TextEditingController(
    text: widget.name,
  )..selection = TextSelection(baseOffset: 0, extentOffset: widget.name.length);
  @override
  void dispose() {
    entry.dispose();
    super.dispose();
  }

  void save() {
    if (entry.text.trim().isNotEmpty) Navigator.pop(context, entry.text.trim());
  }

  @override
  Widget build(BuildContext context) => JamDialog(
    title: 'Rename Workspace',
    body: TextField(
      controller: entry,
      autofocus: true,
      decoration: const InputDecoration(hintText: 'Name'),
      onSubmitted: (_) => save(),
      onChanged: (_) => setState(() {}),
    ),
    actions: [
      JamSecondaryButton('Cancel', () => Navigator.pop(context)),
      FilledButton(
        onPressed: entry.text.trim().isEmpty ? null : save,
        child: const Text('Rename'),
      ),
    ],
  );
}

class _TintDialog extends StatelessWidget {
  const _TintDialog(this.selected);
  final String? selected;
  @override
  Widget build(BuildContext context) {
    const presets = {
      'Default': 'default',
      'Red': '#E46B6B',
      'Orange': '#EAA45D',
      'Yellow': '#D7BE68',
      'Green': '#7FB88A',
      'Teal': '#71B9B4',
      'Blue': '#6EA1E6',
      'Purple': '#B08BDB',
      'Pink': '#D68CB4',
    };
    return JamDialog(
      title: 'Workspace Tint',
      body: Wrap(
        alignment: WrapAlignment.center,
        children: [
          for (final entry in presets.entries)
            JamIconButton(
              label: entry.key,
              isSelected:
                  (selected ?? 'default').toUpperCase() ==
                  entry.value.toUpperCase(),
              onPressed: () => Navigator.pop(context, entry.value),
              icon: Icon(
                entry.value == 'default' ? Icons.block : Icons.circle,
                color: jamTint(entry.value),
              ),
              selectedIcon: Icon(
                Icons.check_circle,
                color: jamTint(entry.value),
              ),
            ),
        ],
      ),
      actions: [JamSecondaryButton('Cancel', () => Navigator.pop(context))],
    );
  }
}
