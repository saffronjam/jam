import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:jam_mobile/connection/connection_issue.dart';
import 'package:jam_mobile/connection/session.dart';
import 'package:jam_mobile/connection/target.dart';
import 'package:jam_mobile/workspace/machine_context.dart';
import 'package:shared_preferences/shared_preferences.dart';

class _Connection extends Fake implements JamSession {
  final closed = Completer<void>();
  @override
  Future<void> get done => closed.future;
  @override
  Future<Map> state() async => {'workspaces': [], 'panes': []};
  @override
  void close() {
    if (!closed.isCompleted) closed.complete();
  }
}

void main() {
  testWidgets('a failed connection logs only the classified issue once', (
    tester,
  ) async {
    SharedPreferences.setMockInitialValues({});
    final lines = <String>[];
    final original = debugPrint;
    debugPrint = (message, {wrapWidth}) => lines.add(message!);
    addTearDown(() => debugPrint = original);
    final machine = MachineContext(
      Target('id', 'private', 'host', 22, 'user'),
      TargetStore(await SharedPreferences.getInstance()),
      verify: (_, _, _) async => true,
      prompt: (_, _, _) async => null,
      ended: () {},
      open: (_, _, _, _, _) async => throw TimeoutException('private data'),
    );
    addTearDown(machine.dispose);
    machine.setVisible(true);
    await tester.pump();
    expect(machine.error, ConnectionIssue.timeout);
    expect(
      lines.single,
      matches(
        RegExp(
          r'^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z WARN \[jam-mobile\] Connection timed out$',
        ),
      ),
    );
  });

  testWidgets(
    'inactive hosts stay signed in, and a lost transport can reconnect on return',
    (tester) async {
      SharedPreferences.setMockInitialValues({});
      final store = TargetStore(await SharedPreferences.getInstance());
      final sessions = <String, List<_Connection>>{};
      final prompts = <String>[];
      final answers = <String>[];
      MachineContext machine(String id) => MachineContext(
        Target(id, id, id, 22, id),
        store,
        verify: (_, _, _) async => true,
        prompt: (label, obscure, reusable) async {
          prompts.add(id);
          return 'password-$id';
        },
        ended: () => fail('Unexpected end of session'),
        open: (target, _, verify, ask, _) async {
          answers.add((await ask('Password...', true, true))!);
          final s = _Connection();
          (sessions[target.id] ??= []).add(s);
          return s;
        },
      );
      final laptop = machine('laptop'), vm = machine('vm');
      addTearDown(laptop.dispose);
      addTearDown(vm.dispose);

      laptop.setVisible(true);
      await tester.pump();
      laptop.workspaceId = 'atlas';
      laptop.paneId = 'right split';
      laptop.setVisible(false);
      vm.setVisible(true);
      await tester.pump();
      vm.setBackground(true);
      vm.setBackground(false);
      await tester.pump();
      expect(laptop.session, same(sessions['laptop']!.single));
      expect(vm.session, same(sessions['vm']!.single));
      expect(prompts, ['laptop', 'vm']);

      sessions['laptop']!.single.close();
      await tester.pump();
      expect(laptop.error, ConnectionIssue.disconnected);
      vm.setVisible(false);
      laptop.setVisible(true);
      await tester.pump();
      expect(laptop.session, same(sessions['laptop']!.last));
      expect(sessions['laptop'], hasLength(2));
      expect(answers, ['password-laptop', 'password-vm', 'password-laptop']);
      expect(prompts, ['laptop', 'vm']);
      expect((laptop.workspaceId, laptop.paneId), ('atlas', 'right split'));
      laptop.setVisible(false);
    },
  );
}
