import 'package:flutter_test/flutter_test.dart';
import 'package:flutter/gestures.dart';
import 'package:jam_mobile/connection/target.dart';
import 'package:jam_mobile/design/jam_style.dart';
import 'package:jam_mobile/workspace/inventory.dart';
import 'package:jam_mobile/workspace/machine_tree.dart';
import 'package:jam_mobile/workspace/terminal_surface.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  testWidgets(
    'machine tree keeps selection and exposes coordinator and linked worktrees',
    (tester) async {
      const laptop = Target(
        'laptop',
        'Studio laptop',
        'laptop.local',
        22,
        'jam',
      );
      final inventory = Inventory({
        'workspaces': [
          {
            'id': 'root',
            'name': 'Atlas',
            'path': '/atlas',
            'branch': 'main',
            'tabs': [],
            'coordinator': {'pane': 'agent'},
          },
          {
            'id': 'child',
            'name': 'Search',
            'path': '/search',
            'repository': '/atlas',
            'branch': 'feature/search',
            'parent': 'root',
            'tabs': [],
          },
        ],
        'panes': [
          {'id': 'agent', 'agent_role': 'coordinator', 'status': 'working'},
        ],
      });
      final collapsed = <String>{};
      bool openedPicker = false;
      (String, bool)? selected;
      await tester.pumpWidget(
        MaterialApp(
          theme: jamTheme('Midnight', Brightness.dark),
          builder: (context, child) => MediaQuery(
            data: MediaQuery.of(context).copyWith(disableAnimations: true),
            child: child!,
          ),
          home: StatefulBuilder(
            builder: (context, update) => MachineTree(
              active: laptop,
              inventory: inventory,
              diffStats: const {'/search': (added: 8000, removed: 392)},
              showMachines: () => openedPicker = true,
              collapsed: collapsed,
              workspace: 'root',
              coordinator: false,
              changeWorkspace: (_, _, _) async {},
              onWorkspace: (w, c) => selected = (w.id, c),
              onToggle: (id) => update(() {
                if (!collapsed.remove(id)) collapsed.add(id);
              }),
              appearance: () {},
              usage: () {},
            ),
          ),
        ),
      );
      final quiet = find.bySemanticsLabel('No pending activity');
      final working = find.bySemanticsLabel('Working');
      expect(quiet, findsNWidgets(2));
      expect(working, findsOneWidget);
      final gutterX = tester.getCenter(quiet.first).dx;
      expect(tester.getCenter(quiet.last).dx, gutterX);
      expect(tester.getCenter(working).dx, gutterX);
      expect(gutterX, lessThan(tester.getTopLeft(find.text('Atlas')).dx));
      expect(find.text('+8K'), findsOneWidget);
      expect(find.text('−392'), findsOneWidget);
      final searchSurface = find
          .ancestor(of: find.text('Search'), matching: find.byType(InkWell))
          .first;
      final overflow = find.bySemanticsLabel('Workspace actions for Search');
      final parentIcon = tester.getCenter(find.byIcon(Icons.folder_outlined));
      expect(
        tester.getRect(searchSurface).left - parentIcon.dx,
        closeTo(18, 1),
      );
      expect(
        tester.getRect(searchSurface).right,
        greaterThanOrEqualTo(tester.getRect(overflow).right),
      );
      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await mouse.addPointer(location: tester.getCenter(find.text('Search')));
      await mouse.moveTo(tester.getCenter(overflow));
      await tester.pumpAndSettle();
      expect(
        tester.getRect(searchSurface).contains(tester.getCenter(overflow)),
        isTrue,
      );
      await mouse.removePointer();
      expect(find.text('WORKSPACES'), findsOneWidget);
      expect(find.text('MACHINES'), findsNothing);
      expect(find.text('Studio laptop'), findsOneWidget);
      await tester.tap(find.bySemanticsLabel('Choose machine'));
      expect(openedPicker, isTrue);
      await tester.tap(find.text('Coordinator'));
      expect(selected, ('root', true));
      await tester.tap(find.text('Search'));
      expect(selected, ('child', false));
      for (final secondary in [false, true]) {
        if (secondary) {
          final mouse = await tester.createGesture(
            kind: PointerDeviceKind.mouse,
            buttons: kSecondaryMouseButton,
          );
          await mouse.down(tester.getCenter(find.text('Atlas')));
          await mouse.up();
          await mouse.removePointer();
        } else {
          await tester.longPress(find.text('Atlas'));
        }
        await tester.pumpAndSettle();
        expect(find.text('Rename…'), findsOneWidget);
        expect(selected, ('child', false));
        await tester.tap(find.text('Open terminal'));
        await tester.pumpAndSettle();
        expect(selected, ('root', false));
        await tester.tap(find.text('Search'));
      }
      final headerY = tester.getCenter(find.text('Studio laptop')).dy;
      await tester.tap(find.bySemanticsLabel('Collapse Atlas'));
      await tester.pumpAndSettle();
      expect(find.text('Search'), findsNothing);
      expect(find.text('Coordinator'), findsNothing);
      expect(tester.getCenter(find.text('Studio laptop')).dy, headerY);
      await tester.tap(find.bySemanticsLabel('Expand Atlas'));
      await tester.pumpAndSettle();
      expect(tester.getCenter(find.text('Studio laptop')).dy, headerY);
    },
  );

  testWidgets('split controls stay inside the current tab at compact width', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(360, 720);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final tabs = [
      PaneTab('console', 'Console', ['a', 'b'], null),
      PaneTab('tests', 'Tests', ['c'], null),
    ];
    var tab = tabs.first;
    var pane = 0;
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: StatefulBuilder(
            builder: (context, update) => TerminalSurface(
              workspace: 'Atlas',
              machine: 'Studio laptop',
              tabs: tabs,
              activeTab: tab.id,
              onTab: (t) => update(() {
                tab = t;
                pane = 0;
              }),
              openTree: () {},
              title: 'Terminal',
              directory: '/home/fixture/atlas',
              showPager: tab.panes.length > 1,
              previous: pane == 0 ? null : () => update(() => pane--),
              next: pane == tab.panes.length - 1
                  ? null
                  : () => update(() => pane++),
              body: Text('Pane ${tab.panes[pane]}'),
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(
      tester
          .widget<IconButton>(
            find.widgetWithIcon(IconButton, Icons.chevron_left),
          )
          .onPressed,
      isNull,
    );
    await tester.tap(find.bySemanticsLabel('Next pane'));
    await tester.pumpAndSettle();
    expect(find.text('Pane b'), findsOneWidget);
    await tester.tap(find.text('Tests'));
    await tester.pumpAndSettle();
    expect(find.text('Pane c'), findsOneWidget);
    expect(find.bySemanticsLabel('Previous pane'), findsNothing);
    expect(find.bySemanticsLabel('Next pane'), findsNothing);
  });
}
