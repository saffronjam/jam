import 'package:material_ui/material_ui.dart';

import '../design/jam_style.dart';
import 'inventory.dart';

class TerminalSurface extends StatelessWidget {
  const TerminalSurface({
    super.key,
    required this.workspace,
    required this.machine,
    required this.tabs,
    required this.activeTab,
    required this.onTab,
    required this.openTree,
    required this.title,
    required this.directory,
    required this.showPager,
    required this.previous,
    required this.next,
    required this.body,
  });
  final String workspace, machine, title, directory;
  final List<PaneTab> tabs;
  final String? activeTab;
  final ValueChanged<PaneTab> onTab;
  final VoidCallback openTree;
  final VoidCallback? previous, next;
  final bool showPager;
  final Widget body;
  @override
  Widget build(BuildContext context) {
    final c = Theme.of(context).colorScheme;
    return SafeArea(
      child: LayoutBuilder(
        builder: (context, box) {
          final folded = box.maxWidth > 500 && box.maxHeight < 215;
          final scale = MediaQuery.textScalerOf(context).scale(14) / 14;
          return Column(
            children: [
              Row(
                children: [
                  SizedBox(
                    width: tabs.isEmpty && !folded
                        ? box.maxWidth
                        : (box.maxWidth * .45).clamp(0, 200 * scale),
                    child: _switcher(context),
                  ),
                  if (tabs.isNotEmpty) ...[
                    Container(width: 1, height: 22, color: c.outlineVariant),
                    Expanded(
                      child: SingleChildScrollView(
                        scrollDirection: Axis.horizontal,
                        padding: const EdgeInsets.symmetric(horizontal: 8),
                        child: Row(
                          children: [
                            for (final tab in tabs)
                              _TabCapsule(
                                key: ValueKey(tab.id),
                                tab: tab,
                                selected: activeTab == tab.id,
                                choose: () => onTab(tab),
                              ),
                          ],
                        ),
                      ),
                    ),
                  ],
                  if (folded) ...[
                    if (tabs.isEmpty) const Spacer(),
                    if (box.maxWidth > 650)
                      SizedBox(
                        width: box.maxWidth * .24,
                        child: _heading(context),
                      ),
                    _pager(context),
                  ],
                ],
              ),
              Expanded(
                child: Padding(
                  padding: const EdgeInsets.fromLTRB(5, 2, 5, 4),
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      borderRadius: BorderRadius.circular(9),
                      border: Border.all(color: c.outline),
                      color: c.surface,
                    ),
                    child: Padding(
                      padding: const EdgeInsets.all(1),
                      child: ClipRRect(
                        borderRadius: BorderRadius.circular(8),
                        child: Column(
                          children: [
                            AnimatedSize(
                              duration: jamMotion(context),
                              alignment: Alignment.topCenter,
                              child: folded
                                  ? const SizedBox.shrink()
                                  : ColoredBox(
                                      color: c.surfaceContainer,
                                      child: Column(
                                        children: [
                                          ConstrainedBox(
                                            constraints: const BoxConstraints(
                                              minHeight: 36,
                                            ),
                                            child: Row(
                                              children: [
                                                Expanded(
                                                  child: _heading(context),
                                                ),
                                                _pager(context),
                                              ],
                                            ),
                                          ),
                                          const Divider(),
                                        ],
                                      ),
                                    ),
                            ),
                            Expanded(child: body),
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ],
          );
        },
      ),
    );
  }

  Widget _heading(BuildContext context) {
    final c = Theme.of(context).colorScheme;
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 8),
      child: LayoutBuilder(
        builder: (context, box) {
          final hasPath = directory.isNotEmpty && box.maxWidth >= 148;
          return Row(
            children: [
              Icon(Icons.terminal, size: 15, color: c.onSurfaceVariant),
              const SizedBox(width: 7),
              Flexible(
                flex: hasPath ? 3 : 1,
                child: Text(
                  title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    fontFamily: terminalFace,
                    fontSize: 12,
                    color: c.onSurface,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              if (hasPath) ...[
                const SizedBox(width: 7),
                Expanded(
                  flex: 5,
                  child: Text(
                    directory,
                    textAlign: TextAlign.end,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontFamily: terminalFace,
                      fontSize: 12,
                      color: c.onSurfaceVariant,
                    ),
                  ),
                ),
              ],
            ],
          );
        },
      ),
    );
  }

  Widget _pager(BuildContext context) => AnimatedSize(
    duration: jamMotion(context),
    alignment: Alignment.centerRight,
    child: Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        if (showPager) ...[
          JamIconButton(
            label: 'Previous pane',
            onPressed: previous,
            icon: const Icon(Icons.chevron_left, size: 17),
          ),
          JamIconButton(
            label: 'Next pane',
            onPressed: next,
            icon: const Icon(Icons.chevron_right, size: 17),
          ),
        ] else
          const SizedBox(width: 10),
      ],
    ),
  );
  Widget _switcher(BuildContext context) {
    final c = Theme.of(context).colorScheme;
    return Semantics(
      button: true,
      label: 'Open machines and workspaces',
      child: InkWell(
        onTap: openTree,
        borderRadius: BorderRadius.circular(7),
        child: ConstrainedBox(
          constraints: const BoxConstraints(minHeight: 48),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 3),
            child: Row(
              children: [
                Icon(
                  Icons.view_sidebar_outlined,
                  size: 17,
                  color: c.onSurfaceVariant,
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        workspace,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(
                          fontWeight: FontWeight.w600,
                          fontSize: 15,
                        ),
                      ),
                      Text(
                        machine,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          color: c.onSurfaceVariant,
                          fontSize: 12,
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
    );
  }
}

class _TabCapsule extends StatefulWidget {
  const _TabCapsule({
    super.key,
    required this.tab,
    required this.selected,
    required this.choose,
  });
  final PaneTab tab;
  final bool selected;
  final VoidCallback choose;
  @override
  State<_TabCapsule> createState() => _TabCapsuleState();
}

class _TabCapsuleState extends State<_TabCapsule> {
  bool pressed = false, focused = false, hovered = false;

  void _reveal() {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && widget.selected) {
        Scrollable.ensureVisible(
          context,
          alignment: .5,
          duration: jamMotion(context),
        );
      }
    });
  }

  @override
  void initState() {
    super.initState();
    if (widget.selected) _reveal();
  }

  @override
  void didUpdateWidget(_TabCapsule old) {
    super.didUpdateWidget(old);
    if (widget.selected && !old.selected) _reveal();
  }

  @override
  Widget build(BuildContext context) {
    final c = Theme.of(context).colorScheme, tint = jamTint(widget.tab.tint);
    final selected = widget.selected;
    final fill = selected
        ? (tint == null ? c.primaryContainer : tabFill(tint))
        : (tint ?? c.surface).withValues(alpha: .09);
    return Semantics(
      selected: selected,
      button: true,
      child: InkWell(
        onTap: widget.choose,
        overlayColor: const WidgetStatePropertyAll(Colors.transparent),
        splashFactory: NoSplash.splashFactory,
        onHighlightChanged: (value) => setState(() => pressed = value),
        onHover: (value) => setState(() => hovered = value),
        onFocusChange: (value) => setState(() => focused = value),
        child: Container(
          alignment: Alignment.center,
          constraints: const BoxConstraints(minHeight: 48),
          padding: const EdgeInsets.symmetric(horizontal: 2),
          child: AnimatedContainer(
            duration: jamMotion(context),
            constraints: BoxConstraints(
              maxWidth: MediaQuery.sizeOf(context).width * .55,
            ),
            padding: const EdgeInsets.symmetric(horizontal: 11, vertical: 5),
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(20),
              color: Color.alphaBlend(
                c.onSurface.withValues(
                  alpha: pressed
                      ? .12
                      : hovered
                      ? .055
                      : 0,
                ),
                fill,
              ),
              border: Border.all(
                color: focused
                    ? c.primary
                    : selected
                    ? Colors.transparent
                    : c.outlineVariant,
              ),
            ),
            child: Text(
              widget.tab.name,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                fontSize: 13,
                fontWeight: selected ? FontWeight.w600 : FontWeight.w500,
                color: selected ? c.onPrimaryContainer : c.onSurfaceVariant,
              ),
            ),
          ),
        ),
      ),
    );
  }
}
