import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../connection/sign_in.dart';
import '../connection/target.dart';
import '../settings/appearance.dart';
import '../terminal/terminal_view.dart';
import 'inventory.dart';
import '../connection/host_key.dart';
import '../connection/target_editor.dart';
import '../design/jam_style.dart';
import '../design/jam_dialog.dart';
import 'machine_tree.dart';
import 'machine_context.dart';
import 'machine_picker.dart';
import 'workspace_menu.dart';
import 'terminal_surface.dart';
import '../usage/usage_dialog.dart';

class MachinePage extends StatefulWidget {
  const MachinePage(this.store, this.appearance, {super.key});
  final TargetStore store;
  final Appearance appearance;
  @override
  State<MachinePage> createState() => _MachinePageState();
}

class _MachinePageState extends State<MachinePage> with WidgetsBindingObserver {
  final hosts = <String, MachineContext>{};
  MachineContext? current, pending;
  DialogRoute<dynamic>? authDialog;
  MachineContext? authOwner;
  bool navigatorOpen = true, background = false;
  String get pref => 'selection.${current!.target.id}';

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    for (final host in hosts.values) {
      host.dispose();
    }
    super.dispose();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.paused ||
        state == AppLifecycleState.resumed) {
      background = state == AppLifecycleState.paused;
      current?.setBackground(background);
      pending?.setBackground(background);
    }
  }

  void _changed() {
    if (!mounted) return;
    final next = pending;
    if (next != null && next.session != null && !next.connecting) {
      current = next;
      pending = null;
      navigatorOpen = true;
    }
    setState(() {});
  }

  Future<T?> _promptFor<T>(MachineContext host, WidgetBuilder builder) async {
    if (!mounted || (pending ?? current) != host) return null;
    final route = DialogRoute<T>(context: context, builder: builder);
    authDialog = route;
    authOwner = host;
    try {
      return await Navigator.of(context).push(route);
    } finally {
      if (authDialog == route) {
        authDialog = null;
        authOwner = null;
      }
    }
  }

  void _ended(MachineContext host) {
    final route = authDialog;
    if (mounted && authOwner == host && route != null && route.isActive) {
      route.navigator?.removeRoute(route);
    }
    if (pending == host && current != host) {
      pending = null;
      host.setVisible(false);
      current?.setVisible(true);
    } else if (current == host) {
      _showMachines();
    }
    _changed();
  }

  MachineContext _create(Target t) {
    late final MachineContext host;
    host = MachineContext(
      t,
      widget.store,
      verify: (type, fp, previous) async =>
          await _promptFor<bool>(
            host,
            (_) => HostKeyReview(host.target, type, fp, previous),
          ) ??
          false,
      prompt: (label, obscure, _) =>
          _promptFor<String>(host, (_) => SignInPrompt(label, obscure)),
      ended: () => _ended(host),
    )..addListener(_changed);
    return host;
  }

  MachineStatus _status(Target t) {
    final host = hosts[t.id];
    if (host == null) return MachineStatus.offline;
    if (host.connecting) return MachineStatus.connecting;
    if (host.session != null) return MachineStatus.online;
    return host.error == null ? MachineStatus.offline : MachineStatus.failed;
  }

  void _target(Target target) {
    final host = hosts.putIfAbsent(target.id, () => _create(target));
    if (pending == host && host.connecting) return;
    FocusManager.instance.primaryFocus?.unfocus();
    if (pending != host) {
      pending?.setVisible(false);
    }
    pending = null;
    if (current != host) {
      current?.setVisible(false);
    }
    if (host.session != null && host.inventory != null) {
      current = host;
      navigatorOpen = true;
    } else {
      pending = host;
    }
    host.setBackground(background);
    host.setVisible(true);
    _changed();
  }

  void _showMachines() {
    FocusManager.instance.primaryFocus?.unfocus();
    pending?.setVisible(false);
    current?.setVisible(false);
    setState(() {
      pending = null;
      current = null;
      navigatorOpen = true;
    });
  }

  void _forget(String id) {
    final host = hosts.remove(id);
    if (host == current) current = null;
    if (host == pending) pending = null;
    host?.dispose();
  }

  void _appearance() => Navigator.push(
    context,
    JamPageRoute(
      from: context,
      builder: (_) => AppearancePage(widget.appearance),
    ),
  );

  void _navigate(bool open) {
    FocusManager.instance.primaryFocus?.unfocus();
    setState(() => navigatorOpen = open);
  }

  void _open(Workspace w, {bool coord = false}) {
    final host = current!;
    setState(() {
      navigatorOpen = false;
      if (host.workspaceId == w.id && host.coordinator == coord) return;
      host.workspaceId = w.id;
      host.coordinator = coord;
      host.tabId = widget.store.prefs.getString('$pref.${w.id}.tab');
      host.paneId = null;
    });
  }

  void _chooseTab(Workspace w, PaneTab tab) {
    setState(() {
      current!.tabId = tab.id;
      current!.paneId = null;
    });
    widget.store.prefs.setString('$pref.${w.id}.tab', tab.id);
  }

  void _choosePane(PaneTab tab, String pane) {
    setState(() => current!.paneId = pane);
    widget.store.prefs.setString('$pref.${tab.id}.pane', pane);
  }

  Future<void> _edit([Target? t]) async {
    final saved = await showDialog<TargetEdit>(
      context: context,
      barrierDismissible: false,
      builder: (_) => TargetEditor(widget.store, target: t),
    );
    if (!mounted || saved == null) return;
    final host = hosts[saved.target.id];
    if (host != null && saved.connectionChanged) {
      final selected = current == host;
      _forget(host.target.id);
      if (selected) _target(saved.target);
    } else {
      host?.target = saved.target;
    }
    setState(() {});
  }

  Future<void> _remove(Target t) async {
    final yes = await showDialog<bool>(
      context: context,
      builder: (ctx) => JamDialog(
        title: 'Remove ${t.name}?',
        body: const Text(
          'Remove this machine and its imported key from this phone?',
        ),
        actions: [
          JamSecondaryButton('Cancel', () => Navigator.pop(ctx, false)),
          FilledButton(
            onPressed: () => Navigator.pop(ctx, true),
            child: const Text('Remove'),
          ),
        ],
      ),
    );
    if (yes != true) return;
    await widget.store.setKey(t, null);
    await widget.store.save(
      widget.store.read()..removeWhere((v) => v.id == t.id),
    );
    if (mounted) {
      setState(() => _forget(t.id));
    }
  }

  Widget _terminal(MachineContext host, Workspace? w, bool keyboardVisible) {
    final inv = host.inventory, session = host.session, error = host.error;
    final connecting = host.connecting, coordinator = host.coordinator;
    final tab =
        w?.tabs.where((t) => t.id == host.tabId).firstOrNull ??
        w?.tabs.where((t) => t.panes.contains(w.activePane)).firstOrNull ??
        w?.tabs.firstOrNull;
    final panes = coordinator ? [?w?.coordinator] : tab?.panes ?? <String>[];
    final last = tab == null
        ? null
        : widget.store.prefs.getString('$pref.${tab.id}.pane');
    final selected = [
      host.paneId,
      last,
      w?.activePane,
      ...panes,
    ].whereType<String>().where(panes.contains).firstOrNull;
    host.tabId = tab?.id;
    host.paneId = selected;
    final index = panes.indexWhere((p) => p == selected);
    final meta = inv?.panes[selected];
    final disconnected = connecting || session == null;
    final message = disconnected
        ? (connecting ? 'Connecting…' : error?.title ?? 'Disconnected')
        : w == null
        ? 'Workspace closed'
        : meta == null
        ? 'No terminal in this tab'
        : meta['exited'] == true
        ? (meta['launch_error'] ?? 'Terminal stopped').toString()
        : null;
    return TerminalSurface(
      workspace: w?.name ?? 'Workspace',
      machine: host.target.name,
      tabs: coordinator ? [] : w?.tabs ?? [],
      activeTab: tab?.id,
      onTab: (t) {
        if (w != null) _chooseTab(w, t);
      },
      openTree: () => _navigate(true),
      title: coordinator ? 'Coordinator' : meta?['title'] ?? 'Terminal',
      directory: meta?['cwd'] ?? '',
      showPager: panes.length > 1,
      previous: index > 0 && tab != null
          ? () => _choosePane(tab, panes[index - 1])
          : null,
      next: index >= 0 && index < panes.length - 1 && tab != null
          ? () => _choosePane(tab, panes[index + 1])
          : null,
      body: message != null
          ? Center(child: Text(message, textAlign: TextAlign.center))
          : TerminalView(
              key: ValueKey((session, selected, meta!['session_generation'])),
              session: session!,
              pane: selected!,
              fontSize: widget.appearance.size,
              keyboardVisible: keyboardVisible,
            ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final host = current;
    final hasTerminal = host?.workspaceId != null;
    final nav = navigatorOpen || !hasTerminal;
    host?.sidebarVisible = nav;
    final w = host?.inventory?.workspaces
        .where((e) => e.id == host.workspaceId)
        .firstOrNull;
    final targets = widget.store.read();
    return PopScope(
      // Route root Back through the Android host even with predictive Back enabled.
      canPop:
          host == null &&
          pending == null &&
          defaultTargetPlatform != TargetPlatform.android,
      onPopInvokedWithResult: (didPop, _) {
        if (didPop) return;
        if (pending != null) {
          _showMachines();
          return;
        }
        if (host == null) {
          if (defaultTargetPlatform == TargetPlatform.android) {
            SystemNavigator.pop();
          }
          return;
        }
        if (nav) {
          _showMachines();
        } else {
          _navigate(true);
        }
      },
      child: Scaffold(
        body: AnimatedSwitcher(
          duration: jamMotion(context, 200),
          layoutBuilder: (current, previous) => Stack(
            fit: StackFit.expand,
            children: [
              if (host == null) ?current,
              for (final old in previous)
                ExcludeFocus(
                  child: ExcludeSemantics(child: IgnorePointer(child: old)),
                ),
              if (host != null) ?current,
            ],
          ),
          transitionBuilder: (child, animation) =>
              child.key == const ValueKey('detail')
              ? SlideTransition(
                  position: animation.drive(
                    Tween(
                      begin: const Offset(1, 0),
                      end: Offset.zero,
                    ).chain(CurveTween(curve: Curves.easeOutCubic)),
                  ),
                  child: child,
                )
              : child,
          child: host == null
              ? MachinePicker(
                  key: const ValueKey('picker'),
                  targets: targets,
                  status: _status,
                  select: _target,
                  disconnect: (t) => setState(() => _forget(t.id)),
                  edit: _edit,
                  remove: _remove,
                  appearance: _appearance,
                )
              : ColoredBox(
                  key: const ValueKey('detail'),
                  color: Theme.of(context).scaffoldBackgroundColor,
                  child: Stack(
                    fit: StackFit.expand,
                    children: [
                      if (hasTerminal)
                        ExcludeFocus(
                          excluding: nav,
                          child: ExcludeSemantics(
                            excluding: nav,
                            child: IgnorePointer(
                              ignoring: nav,
                              child: _terminal(
                                host,
                                w,
                                MediaQuery.viewInsetsOf(context).bottom > 0,
                              ),
                            ),
                          ),
                        ),
                      Positioned.fill(
                        key: const ValueKey('navigator'),
                        child: ExcludeFocus(
                          excluding: !nav,
                          child: ExcludeSemantics(
                            excluding: !nav,
                            child: IgnorePointer(
                              ignoring: !nav,
                              child: AnimatedSlide(
                                offset: nav ? Offset.zero : const Offset(-1, 0),
                                curve: Curves.easeOutCubic,
                                duration: jamMotion(context, 200),
                                child: MachineTree(
                                  active: host.target,
                                  inventory: host.inventory!,
                                  showMachines: _showMachines,
                                  collapsed: host.collapsed,
                                  workspace: host.workspaceId,
                                  coordinator: host.coordinator,
                                  onWorkspace: (w, coord) =>
                                      _open(w, coord: coord),
                                  changeWorkspace: (w, change, value) async {
                                    final connected = host.session;
                                    if (connected == null) {
                                      throw StateError('Disconnected');
                                    }
                                    final result =
                                        change == WorkspaceChange.rename
                                        ? await connected.renameWorkspace(
                                            w.id,
                                            value,
                                          )
                                        : await connected.tintWorkspace(
                                            w.id,
                                            value,
                                          );
                                    if (mounted && host.session == connected) {
                                      setState(
                                        () =>
                                            host.inventory = Inventory(result),
                                      );
                                    }
                                  },
                                  onToggle: (id) => setState(() {
                                    if (!host.collapsed.remove(id)) {
                                      host.collapsed.add(id);
                                    }
                                  }),
                                  appearance: _appearance,
                                  diffStats: host.diffStats,
                                  usage: host.session == null
                                      ? null
                                      : () {
                                          final session = host.session!;
                                          showDialog<void>(
                                            context: context,
                                            builder: (_) => UsageDialog(
                                              session: session,
                                              machine: host.target,
                                              prefs: widget.store.prefs,
                                            ),
                                          );
                                        },
                                ),
                              ),
                            ),
                          ),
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
