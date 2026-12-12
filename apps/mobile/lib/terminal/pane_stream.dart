import 'dart:async';

import 'package:flutter/foundation.dart';

import '../connection/protocol.dart';
import '../connection/session.dart';
import 'mirror.dart';

class PaneStream extends ChangeNotifier {
  PaneStream(this.session, this.pane);
  final JamSession session;
  final String pane;
  final mirror = TerminalMirror();
  JamChannel? channel;
  Map<String, dynamic>? frame;
  String? message;
  bool live = false, closed = false, canRetry = false;
  Timer? paint;
  Uint8List _bytes(dynamic value) =>
      value is Uint8List ? value : Uint8List.fromList(List<int>.from(value));

  Future<void> start() async {
    for (var attempt = 0; !closed; attempt++) {
      JamChannel? opened;
      try {
        opened = await session.open({
          'Attach': {'pane': pane},
        });
        if (closed) return;
        channel = opened;
        int? seq;
        while (!closed) {
          final event = seq == null
              ? await opened.next().timeout(JamSession.timeout)
              : await opened.next();
          if (closed) return;
          if (event == 'Exited') {
            live = false;
            message = 'Terminal stopped';
            notifyListeners();
            return;
          }
          if (event is! Map || event.length != 1) {
            throw const FormatException('Unexpected terminal event');
          }
          final tag = event.keys.single;
          final value = event[tag] as Map;
          final number = value['seq'] as int;
          if (tag == 'Snapshot') {
            mirror.snapshot(_bytes(value['bytes']));
            live = true;
            message = null;
          } else {
            if (seq == null || number != seq + 1) {
              throw const FormatException('Terminal sequence gap');
            }
            switch (tag) {
              case 'Output':
                mirror.output(_bytes(value['bytes']));
              case 'Geometry':
                mirror.geometry(value['cols'], value['rows']);
              default:
                throw const FormatException('Unknown terminal event');
            }
          }
          seq = number;
          schedulePaint();
        }
      } catch (e) {
        if (closed) return;
        live = false;
        canRetry = attempt >= 2;
        message = canRetry
            ? 'Terminal connection lost'
            : 'Reconnecting terminal…';
        notifyListeners();
        if (attempt >= 2) return;
      } finally {
        if (opened != null) session.release(opened);
        channel = null;
      }
      await Future<void>.delayed(Duration(milliseconds: 350 * (attempt + 1)));
    }
  }

  void schedulePaint() {
    paint ??= Timer(const Duration(milliseconds: 24), () {
      paint = null;
      if (closed || !mirror.ready) return;
      try {
        final next = mirror.frame();
        if (next == null) {
          schedulePaint();
          return;
        }
        frame = next;
      } catch (e) {
        message = 'Couldn’t display this terminal.';
        canRetry = true;
        live = false;
      }
      notifyListeners();
    });
  }

  void scroll(int lines) {
    if (!mirror.ready) return;
    mirror.scroll(lines);
    schedulePaint();
  }

  @override
  void dispose() {
    closed = true;
    paint?.cancel();
    if (channel != null) session.release(channel!);
    mirror.dispose();
    super.dispose();
  }
}
