import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../connection/session.dart';
import '../design/jam_style.dart';
import '../design/jam_dialog.dart';
import '../design/jam_context_menu.dart';
import 'grid.dart';
import 'pane_stream.dart';

class TerminalView extends StatefulWidget {
  const TerminalView({
    super.key,
    required this.session,
    required this.pane,
    required this.fontSize,
    required this.keyboardVisible,
  });
  final JamSession session;
  final String pane;
  final double fontSize;
  final bool keyboardVisible;
  @override
  State<TerminalView> createState() => _TerminalViewState();
}

class _TerminalViewState extends State<TerminalView> {
  late PaneStream feed;
  final focus = FocusNode();
  // A preceding character lets the IME express Backspace even at a fresh prompt.
  static const sentinel = '\u200b';
  final editor = TextEditingController.fromValue(
    const TextEditingValue(
      text: sentinel,
      selection: TextSelection.collapsed(offset: 1),
    ),
  );
  bool ctrl = false, follow = true;
  Offset offset = Offset.zero;
  double historyDrag = 0;
  @override
  void initState() {
    super.initState();
    _attach();
    editor.addListener(_edit);
    focus.addListener(_focus);
  }

  void _focus() {
    if (mounted) setState(() {});
  }

  void _attach() {
    feed = PaneStream(widget.session, widget.pane)..addListener(_refresh);
    unawaited(feed.start());
  }

  void _refresh() {
    if (mounted) setState(() {});
  }

  @override
  void dispose() {
    feed.dispose();
    focus.dispose();
    editor.dispose();
    super.dispose();
  }

  void _input(Future<void> Function() send) {
    if (!feed.live) return;
    if (!follow) {
      follow = true;
      feed.scroll(0x3fffffff);
    }
    unawaited(
      send().catchError((Object error) {
        if (mounted) {
          focus.unfocus();
          setState(() {
            feed.live = false;
            feed.canRetry = true;
            feed.message = 'Terminal input interrupted';
          });
        }
      }),
    );
  }

  void _key(int code, [int mods = 0, String text = '']) =>
      _input(() => widget.session.key(widget.pane, code, mods, text));
  void _edit() {
    final v = editor.value;
    if (v.composing.isValid && !v.composing.isCollapsed || v.text == sentinel) {
      return;
    }
    final text = v.text.startsWith(sentinel) ? v.text.substring(1) : v.text;
    editor.value = const TextEditingValue(
      text: sentinel,
      selection: TextSelection.collapsed(offset: 1),
    );
    if (text.isEmpty) {
      _key(53);
      return;
    }
    if (ctrl && text.length == 1) {
      final code = text.toLowerCase().codeUnitAt(0) - 97;
      if (code >= 0 && code < 26) {
        _key(20 + code, 2, text);
        setState(() => ctrl = false);
        return;
      }
    }
    _input(() => widget.session.text(widget.pane, text));
  }

  static final keys = {
    LogicalKeyboardKey.escape: 120,
    LogicalKeyboardKey.tab: 64,
    LogicalKeyboardKey.enter: 58,
    LogicalKeyboardKey.numpadEnter: 58,
    LogicalKeyboardKey.backspace: 53,
    LogicalKeyboardKey.delete: 68,
    LogicalKeyboardKey.arrowUp: 78,
    LogicalKeyboardKey.arrowDown: 75,
    LogicalKeyboardKey.arrowLeft: 76,
    LogicalKeyboardKey.arrowRight: 77,
    LogicalKeyboardKey.home: 71,
    LogicalKeyboardKey.end: 69,
    LogicalKeyboardKey.pageUp: 74,
    LogicalKeyboardKey.pageDown: 73,
  };
  final heldKeys = <PhysicalKeyboardKey, int>{};
  KeyEventResult _hardware(FocusNode _, KeyEvent e) {
    final kb = HardwareKeyboard.instance;
    var code = keys[e.logicalKey];
    if (e is KeyUpEvent) code = heldKeys.remove(e.physicalKey);
    final functionIndex = e.logicalKey.keyId - LogicalKeyboardKey.f1.keyId;
    if (functionIndex >= 0 && functionIndex < 24) code = 121 + functionIndex;
    final label = e.logicalKey.keyLabel.toLowerCase();
    if (code == null &&
        (kb.isControlPressed || kb.isAltPressed) &&
        label.length == 1) {
      final i = label.codeUnitAt(0) - 97;
      if (i >= 0 && i < 26) code = 20 + i;
    }
    if (code == null) return KeyEventResult.ignored;
    if (e is! KeyUpEvent) heldKeys[e.physicalKey] = code;
    final mods =
        (kb.isShiftPressed ? 1 : 0) |
        (kb.isControlPressed ? 2 : 0) |
        (kb.isAltPressed ? 4 : 0) |
        (kb.isMetaPressed ? 8 : 0);
    final terminalKey = code;
    _input(
      () => widget.session.key(
        widget.pane,
        terminalKey,
        mods,
        e.character ?? '',
        e is KeyUpEvent,
      ),
    );
    return KeyEventResult.handled;
  }

  void _keyboard() {
    if (!feed.live) return;
    follow = true;
    feed.scroll(0x3fffffff);
    focus.requestFocus();
    SystemChannels.textInput.invokeMethod<void>('TextInput.show');
  }

  Future<void> _actions(Offset point) async {
    final frame = feed.frame;
    if (frame == null) return;
    final action = await showJamMenu<String>(context, point, [
      const PopupMenuItem(value: 'copy', child: Text('Select and copy')),
      PopupMenuItem(
        value: 'paste',
        enabled: feed.live,
        child: const Text('Paste'),
      ),
    ]);
    if (!mounted) return;
    if (action == 'paste') {
      final data = await Clipboard.getData(Clipboard.kTextPlain);
      if (mounted && data?.text != null) {
        _input(() => widget.session.paste(widget.pane, data!.text!));
      }
    } else if (action == 'copy') {
      final text = frameText(frame);
      await showDialog<void>(
        context: context,
        builder: (ctx) => JamDialog(
          title: 'Terminal text',
          body: Container(
            constraints: BoxConstraints(
              maxHeight: MediaQuery.sizeOf(ctx).height * .5,
            ),
            decoration: BoxDecoration(
              color: Theme.of(ctx).colorScheme.surface,
              borderRadius: BorderRadius.circular(12),
            ),
            child: SingleChildScrollView(
              padding: const EdgeInsets.all(12),
              child: SelectableText(
                text,
                style: TextStyle(
                  fontFamily: terminalFace,
                  fontSize: widget.fontSize,
                ),
              ),
            ),
          ),
          actions: [
            JamSecondaryButton('Close', () => Navigator.pop(ctx)),
            FilledButton(
              onPressed: () {
                Clipboard.setData(ClipboardData(text: text));
                Navigator.pop(ctx);
              },
              child: const Text('Copy all'),
            ),
          ],
        ),
      );
    }
  }

  Widget _notice() => Wrap(
    alignment: WrapAlignment.center,
    crossAxisAlignment: WrapCrossAlignment.center,
    children: [
      Text(feed.message!),
      if (feed.canRetry)
        TextButton(
          onPressed: () {
            feed.dispose();
            setState(_attach);
          },
          child: const Text('Reconnect'),
        ),
    ],
  );

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme,
        frame = feed.frame,
        size = MediaQuery.textScalerOf(context).scale(widget.fontSize),
        cell = GridPainter.metrics(size);
    final grid = ColoredBox(
      color: scheme.surface,
      child: Stack(
        children: [
          // The text field serves the platform input connection; the grid paints its own cursor.
          Positioned(
            left: 0,
            top: 0,
            width: 1,
            height: 1,
            child: ExcludeSemantics(
              child: Opacity(
                opacity: 0,
                child: Focus(
                  onKeyEvent: _hardware,
                  child: TextField(
                    focusNode: focus,
                    controller: editor,
                    readOnly: !feed.live,
                    autocorrect: false,
                    enableSuggestions: false,
                    smartQuotesType: SmartQuotesType.disabled,
                    smartDashesType: SmartDashesType.disabled,
                    textInputAction: TextInputAction.send,
                    onEditingComplete: () => _key(58),
                  ),
                ),
              ),
            ),
          ),
          Positioned.fill(
            left: 5,
            right: 5,
            top: 3,
            bottom: 3,
            child: LayoutBuilder(
              builder: (context, box) {
                if (frame == null) {
                  return Center(
                    child: feed.message == null
                        ? const CircularProgressIndicator()
                        : _notice(),
                  );
                }
                final maxX = math.max(
                  0.0,
                  cell.width * frame['cols'] - box.maxWidth,
                );
                final maxY = math.max(
                  0.0,
                  cell.height * frame['rows'] - box.maxHeight,
                );
                final cursor = frame['cursor'];
                var dx = offset.dx.clamp(0.0, maxX),
                    dy = offset.dy.clamp(0.0, maxY);
                if (follow && frame['cursor_visible']) {
                  final x = cell.width * cursor[0], y = cell.height * cursor[1];
                  dx = dx.clamp(
                    math.min(
                      maxX,
                      math.max(
                        0,
                        x + math.min(cell.width, box.maxWidth) - box.maxWidth,
                      ),
                    ),
                    math.min(maxX, x),
                  );
                  dy = dy.clamp(
                    math.min(
                      maxY,
                      math.max(
                        0,
                        y +
                            math.min(cell.height, box.maxHeight) -
                            box.maxHeight,
                      ),
                    ),
                    math.min(maxY, y),
                  );
                }
                offset = Offset(dx, dy);
                return Semantics(
                  label: 'Terminal',
                  button: true,
                  onTap: _keyboard,
                  child: GestureDetector(
                    behavior: HitTestBehavior.opaque,
                    onTap: _keyboard,
                    onLongPressStart: (d) => _actions(d.globalPosition),
                    onSecondaryTapUp: (d) => _actions(d.globalPosition),
                    onPanUpdate: (d) {
                      follow = false;
                      final desired = offset.dy - d.delta.dy;
                      final next = desired.clamp(0.0, maxY);
                      historyDrag += desired - next;
                      final lines = historyDrag ~/ cell.height;
                      if (lines != 0) {
                        historyDrag -= lines * cell.height;
                        feed.scroll(lines);
                      }
                      setState(
                        () => offset = Offset(
                          (offset.dx - d.delta.dx).clamp(0.0, maxX),
                          next,
                        ),
                      );
                    },
                    child: CustomPaint(
                      painter: GridPainter(frame, offset, size, cell, scheme),
                    ),
                  ),
                );
              },
            ),
          ),
          if (feed.message != null && frame != null)
            Positioned(
              left: 0,
              right: 0,
              bottom: 0,
              child: ColoredBox(
                color: scheme.surfaceContainerHighest,
                child: Padding(
                  padding: const EdgeInsets.all(8),
                  child: _notice(),
                ),
              ),
            ),
        ],
      ),
    );
    return LayoutBuilder(
      builder: (context, box) {
        final side = box.maxWidth > 500 && box.maxHeight < 185;
        return Flex(
          direction: side ? Axis.horizontal : Axis.vertical,
          children: [
            Expanded(child: grid),
            if (widget.keyboardVisible && focus.hasFocus && feed.live)
              KeyboardAccessory(
                side: side,
                ctrl: ctrl,
                press: (code) {
                  if (code == -1) {
                    setState(() => ctrl = !ctrl);
                  } else {
                    _key(code, ctrl ? 2 : 0);
                    if (ctrl) setState(() => ctrl = false);
                  }
                },
              ),
          ],
        );
      },
    );
  }
}

class KeyboardAccessory extends StatelessWidget {
  const KeyboardAccessory({
    super.key,
    required this.side,
    required this.ctrl,
    required this.press,
  });
  final bool side, ctrl;
  final ValueChanged<int> press;
  static const keys = [
    ('Esc', 'Escape', 120, null),
    ('Tab', 'Tab', 64, null),
    ('Ctrl', 'Control', -1, null),
    ('', 'Arrow left', 76, Icons.arrow_back),
    ('', 'Arrow down', 75, Icons.arrow_downward),
    ('', 'Arrow up', 78, Icons.arrow_upward),
    ('', 'Arrow right', 77, Icons.arrow_forward),
  ];
  @override
  Widget build(BuildContext context) {
    final c = Theme.of(context).colorScheme;
    Widget keyRow(double width) => Wrap(
      children: [
        for (final (text, label, code, icon) in keys)
          Semantics(
            button: true,
            label: label,
            selected: code == -1 ? ctrl : null,
            child: InkWell(
              canRequestFocus: false,
              onTap: () => press(code),
              child: Container(
                width: width,
                constraints: const BoxConstraints(minHeight: 48),
                alignment: Alignment.center,
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    color: code == -1 && ctrl
                        ? c.primaryContainer
                        : Colors.transparent,
                    borderRadius: BorderRadius.circular(5),
                  ),
                  child: Padding(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 3,
                      vertical: 4,
                    ),
                    child: ExcludeSemantics(
                      child: icon != null
                          ? Icon(icon, size: 17, color: c.onSurfaceVariant)
                          : Text(
                              text,
                              style: TextStyle(
                                fontFamily: terminalFace,
                                fontSize: 12,
                                color: code == -1 && ctrl
                                    ? c.onPrimaryContainer
                                    : c.onSurface,
                              ),
                            ),
                    ),
                  ),
                ),
              ),
            ),
          ),
      ],
    );
    if (side) {
      return Container(
        width: 193,
        decoration: BoxDecoration(
          color: c.surfaceContainer,
          border: Border(left: BorderSide(color: c.outlineVariant)),
        ),
        child: Center(child: SingleChildScrollView(child: keyRow(48))),
      );
    }
    return Material(
      color: c.surfaceContainer,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          const Divider(),
          LayoutBuilder(
            builder: (context, box) => SingleChildScrollView(
              scrollDirection: Axis.horizontal,
              child: keyRow(math.max(48.0, box.maxWidth / keys.length)),
            ),
          ),
        ],
      ),
    );
  }
}
