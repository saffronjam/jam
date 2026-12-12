import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:jam_mobile/connection/protocol.dart';
import 'package:jam_mobile/workspace/inventory.dart';

void main() {
  test('split headers, split payloads and adjacent frames', () async {
    final hello = {'Hello': jamVersion};
    final bytes = [...encodeFrame(hello), ...encodeFrame('Exited')];
    for (var split = 0; split <= bytes.length; split++) {
      final stream = Stream.fromIterable([
        Uint8List.fromList(bytes.sublist(0, split)),
        Uint8List.fromList(bytes.sublist(split)),
      ]);
      expect(await decodeFrames(stream).toList(), [hello, 'Exited']);
    }
  });

  test('incomplete and oversized frames fail before dispatch', () async {
    for (final bytes in [
      [0, 0, 0],
      [0, 0, 0, 2, 1],
      [4, 0, 0, 1],
    ]) {
      final stream = Stream.value(Uint8List.fromList(bytes));
      await expectLater(decodeFrames(stream).toList(), throwsFormatException);
    }
  });

  test(
    'worktrees retain server order and split leaves stay within their tab',
    () {
      Map row(String id, String? parent) => {
        'id': id,
        'name': id,
        'path': '/tmp',
        'parent': parent,
        'tabs': [],
      };
      final inv = Inventory({
        'workspaces': [
          row('worktree-b', 'repo'),
          row('repo', null),
          row('worktree-a', 'repo'),
        ],
        'panes': [],
      });
      expect(inv.ordered.map((entry) => (entry.$1.id, entry.$2)), [
        ('repo', 0),
        ('worktree-b', 1),
        ('worktree-a', 1),
      ]);
      final tab = PaneTab.from({
        'id': 'console',
        'name': 'Console',
        'root': {
          'Split': {
            'a': {'Leaf': 'A'},
            'b': {
              'Split': {
                'a': {'Leaf': 'B'},
                'b': {'Leaf': 'C'},
              },
            },
          },
        },
      });
      expect(tab.panes, ['A', 'B', 'C']);
    },
  );
}
