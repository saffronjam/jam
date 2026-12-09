import 'package:material_ui/material_ui.dart';

import '../connection/target.dart';
import '../design/jam_context_menu.dart';
import '../design/jam_style.dart';

enum MachineStatus { offline, connecting, online, failed }

class MachineIndicator extends StatelessWidget {
  const MachineIndicator(this.status, {super.key});
  final MachineStatus status;
  @override
  Widget build(BuildContext context) => SizedBox.square(
    dimension: 12,
    child: Center(
      child: switch (status) {
        MachineStatus.offline => null,
        MachineStatus.connecting => Semantics(
          label: 'Connecting',
          excludeSemantics: true,
          child: CircularProgressIndicator(
            constraints: const BoxConstraints.tightFor(width: 12, height: 12),
            padding: EdgeInsets.zero,
            strokeWidth: 1.6,
            strokeCap: StrokeCap.round,
            value: MediaQuery.disableAnimationsOf(context) ? .72 : null,
          ),
        ),
        _ => Semantics(
          label: status == MachineStatus.online ? 'Connected' : 'Disconnected',
          child: DecoratedBox(
            decoration: BoxDecoration(
              shape: BoxShape.circle,
              color: status == MachineStatus.online
                  ? const Color(0xff47ad74)
                  : Theme.of(context).colorScheme.error,
            ),
            child: const SizedBox.square(dimension: 6),
          ),
        ),
      },
    ),
  );
}

class MachinePicker extends StatelessWidget {
  const MachinePicker({
    super.key,
    required this.targets,
    required this.status,
    required this.select,
    required this.disconnect,
    required this.edit,
    required this.remove,
    required this.appearance,
  });
  final List<Target> targets;
  final MachineStatus Function(Target) status;
  final ValueChanged<Target> select, remove, disconnect;
  final void Function(Target?) edit;
  final VoidCallback appearance;

  @override
  Widget build(BuildContext context) {
    final c = Theme.of(context).colorScheme;
    return Scaffold(
      appBar: AppBar(
        title: const Text('Machines'),
        actions: [
          JamIconButton(
            label: 'Add Machine',
            icon: const Icon(Icons.add),
            onPressed: () => edit(null),
          ),
          JamIconButton(
            label: 'Appearance',
            onPressed: appearance,
            icon: const JamGlyph('settings'),
          ),
        ],
      ),
      body: SafeArea(
        top: false,
        child: Column(
          children: [
            const Divider(),
            Expanded(
              child: ListView(
                padding: const EdgeInsets.symmetric(
                  horizontal: 10,
                  vertical: 6,
                ),
                children: [
                  for (final t in targets)
                    InkWell(
                      key: ValueKey(t.id),
                      excludeFromSemantics: true,
                      onTap: () => select(t),
                      borderRadius: BorderRadius.circular(8),
                      hoverColor: c.onSurface.withValues(alpha: .055),
                      child: JamContextMenu<String>(
                        label: 'Machine actions for ${t.name}',
                        items: [
                          if (status(t) == MachineStatus.online)
                            const PopupMenuItem(
                              value: 'disconnect',
                              child: Text('Disconnect'),
                            ),
                          const PopupMenuItem(
                            value: 'edit',
                            child: Text('Edit Machine…'),
                          ),
                          const PopupMenuDivider(height: 1),
                          const PopupMenuItem(
                            value: 'remove',
                            child: Text('Remove Machine…'),
                          ),
                        ],
                        onSelected: (action) => switch (action) {
                          'edit' => edit(t),
                          'disconnect' => disconnect(t),
                          _ => remove(t),
                        },
                        child: Semantics(
                          button: true,
                          onTap: () => select(t),
                          child: Padding(
                            padding: const EdgeInsets.symmetric(
                              vertical: 12,
                              horizontal: 8,
                            ),
                            child: Row(
                              children: [
                                Icon(
                                  Icons.desktop_windows_outlined,
                                  size: 19,
                                  color: c.onSurface,
                                ),
                                const SizedBox(width: 12),
                                Expanded(
                                  child: Column(
                                    crossAxisAlignment:
                                        CrossAxisAlignment.start,
                                    children: [
                                      Row(
                                        children: [
                                          Flexible(
                                            child: Text(
                                              t.name,
                                              maxLines: 1,
                                              overflow: TextOverflow.ellipsis,
                                              style: const TextStyle(
                                                fontWeight: FontWeight.w600,
                                                fontSize: 16,
                                              ),
                                            ),
                                          ),
                                          const SizedBox(width: 7),
                                          MachineIndicator(status(t)),
                                        ],
                                      ),
                                      Text(
                                        t.endpoint,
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
                          ),
                        ),
                      ),
                    ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}
