import 'package:flutter_test/flutter_test.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import 'package:jam_mobile/main.dart';
import 'package:jam_mobile/connection/target.dart';
import 'package:jam_mobile/settings/appearance.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

void main() {
  testWidgets('Android Back dismisses a dialog before backgrounding Machines', (
    tester,
  ) async {
    SharedPreferences.setMockInitialValues({});
    final prefs = await SharedPreferences.getInstance();
    final messenger = tester.binding.defaultBinaryMessenger;
    var exits = 0;
    messenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      if (call.method == 'SystemNavigator.pop') exits++;
      return null;
    });
    addTearDown(
      () => messenger.setMockMethodCallHandler(SystemChannels.platform, null),
    );
    await tester.pumpWidget(JamApp(TargetStore(prefs), Appearance(prefs)));
    final route = ModalRoute.of(tester.element(find.text('Machines')))!;
    expect(route.popDisposition, RoutePopDisposition.doNotPop);
    await tester.tap(find.bySemanticsLabel('Add Machine'));
    await tester.pumpAndSettle();
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.byType(Dialog), findsNothing);
    expect(exits, 0);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(exits, 1);
    expect(find.text('Machines'), findsOneWidget);
  }, variant: TargetPlatformVariant.only(TargetPlatform.android));

  test('destinations round trip from saved machines, including IPv6', () {
    for (final host in ['lab.local', '10.0.2.2', 'fd12:3456::1']) {
      final original = Target('id', 'Lab', host, 2201, 'dev');
      expect(parseDestination(original.endpoint), (
        user: 'dev',
        host: host,
        port: 2201,
      ));
    }
    expect(parseDestination('fd12::1'), (user: '', host: 'fd12::1', port: 22));
    expect(parseDestination('lab.local'), (
      user: '',
      host: 'lab.local',
      port: 22,
    ));
    for (final invalid in [
      'dev@',
      '@lab',
      'dev@lab:0',
      'lab:65536',
      'lab:',
      '[bad]:22',
      'x@y@z',
      'dev@a b',
    ]) {
      expect(() => parseDestination(invalid), throwsFormatException);
    }
  });

  testWidgets(
    'machine dialog validates, saves and edits a custom destination',
    (tester) async {
      SharedPreferences.setMockInitialValues({});
      FlutterSecureStorage.setMockInitialValues({});
      final prefs = await SharedPreferences.getInstance();
      final store = TargetStore(prefs);
      await tester.pumpWidget(JamApp(store, Appearance(prefs)));
      final addMachine = find.bySemanticsLabel('Add Machine');
      expect(
        find.descendant(of: find.byType(AppBar), matching: addMachine),
        findsOneWidget,
      );
      expect(find.text('Add Machine'), findsNothing);
      await tester.tap(addMachine);
      await tester.pumpAndSettle();
      expect(find.byType(Dialog), findsOneWidget);
      expect(find.byType(TextField), findsNWidgets(2));
      expect(
        tester
            .widget<FilledButton>(find.widgetWithText(FilledButton, 'Continue'))
            .onPressed,
        isNull,
      );
      await tester.enterText(find.byType(TextField).first, 'Lab');
      await tester.enterText(find.byType(TextField).last, 'dev@host:99999');
      await tester.pump();
      await tester.tap(find.text('Continue'));
      await tester.pumpAndSettle();
      expect(find.text('Use a port between 1 and 65535.'), findsOneWidget);
      await tester.enterText(find.byType(TextField).last, 'dev@[fd12::3]:2202');
      await tester.pump();
      await tester.tap(find.text('Continue'));
      await tester.pumpAndSettle();
      expect(find.text('Import private key…'), findsOneWidget);
      await tester.tap(find.bySemanticsLabel('Back'));
      await tester.pumpAndSettle();
      expect(find.text('dev@[fd12::3]:2202'), findsOneWidget);
      await tester.pump();
      await tester.tap(find.text('Continue'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Add'));
      await tester.pumpAndSettle();
      expect(store.read().single.endpoint, 'dev@[fd12::3]:2202');
      expect(find.byIcon(Icons.chevron_right), findsNothing);
      final machineRow = find
          .ancestor(of: find.text('Lab'), matching: find.byType(InkWell))
          .first;
      final actions = find.bySemanticsLabel('Machine actions for Lab');
      expect(
        tester.getRect(machineRow).right,
        greaterThanOrEqualTo(tester.getRect(actions).right),
      );
      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await mouse.addPointer(
        location: tester.getCenter(
          find.bySemanticsLabel('Machine actions for Lab'),
        ),
      );
      await tester.pump(const Duration(seconds: 2));
      expect(
        find.text('Machine actions for Lab', findRichText: true),
        findsNothing,
      );
      await mouse.removePointer();
      await tester.tap(find.bySemanticsLabel('Machine actions for Lab'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Edit Machine…'));
      await tester.pumpAndSettle();
      expect(find.text('dev@[fd12::3]:2202'), findsWidgets);
      expect(find.bySemanticsLabel('Close'), findsNothing);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(find.byType(Dialog), findsNothing);
    },
  );

  testWidgets('one color mode is selected, persisted and restored', (
    tester,
  ) async {
    SharedPreferences.setMockInitialValues({'mode': 'dark'});
    final prefs = await SharedPreferences.getInstance();
    await tester.pumpWidget(JamApp(TargetStore(prefs), Appearance(prefs)));
    await tester.tap(find.bySemanticsLabel('Appearance'));
    await tester.pumpAndSettle();
    final group = find.byType(SegmentedButton<ThemeMode>);
    expect(tester.widget<SegmentedButton<ThemeMode>>(group).selected, {
      ThemeMode.dark,
    });
    expect(find.text('Console'), findsNothing);
    for (final name in ['Light', 'Dark', 'System']) {
      await tester.tap(find.text(name));
      await tester.pumpAndSettle();
      expect(prefs.getString('mode'), name.toLowerCase());
    }
    await tester.tap(find.bySemanticsLabel('Back'));
    await tester.pumpAndSettle();
    await tester.tap(find.bySemanticsLabel('Appearance'));
    await tester.pumpAndSettle();
    expect(tester.widget<SegmentedButton<ThemeMode>>(group).selected, {
      ThemeMode.system,
    });
  });
}
