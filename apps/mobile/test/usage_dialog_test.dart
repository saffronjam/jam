import 'package:flutter_test/flutter_test.dart';
import 'package:jam_mobile/connection/session.dart';
import 'package:jam_mobile/connection/target.dart';
import 'package:jam_mobile/design/jam_style.dart';
import 'package:jam_mobile/usage/usage_dialog.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

class _UsageFixture extends Fake implements JamSession {
  final redemptions = <Map>[];
  static const reports = [
    {
      'provider': 'claude',
      'profile_key': 'claude-dev',
      'account_key': 'claude-account',
      'account_label': 'dev@example.net',
      'last_success_at': 1796752800,
      'windows': [
        {'label': '5h', 'percent': 0, 'resets_at': 1796772000},
        {'label': '7d', 'percent': 53, 'resets_at': 1797141600},
        {'label': '7d Fable', 'percent': 100, 'resets_at': 1797141600},
      ],
      'extra': {
        'label': 'Extra usage',
        'unit': 'EUR',
        'used': 537.4,
        'limit': 700,
      },
    },
    {
      'provider': 'codex',
      'profile_key': 'codex-dev',
      'account_key': 'codex-account',
      'account_label': 'dev@example.net',
      'last_success_at': 1796752800,
      'windows': [
        {'label': '7d', 'percent': 74, 'resets_at': 1797141600},
      ],
      'extra': {'label': 'Credits', 'unit': 'credits', 'balance': 85794},
    },
  ];

  @override
  Future<T> request<T>(Object command, String reply) async {
    if (reply == 'AgentUsage') return reports as T;
    final params = (command as Map).values.single as Map;
    if (reply == 'UsageResetCredits') {
      return (params['profile'] == 'claude-dev' && redemptions.length < 2
              ? {
                  'available': 1,
                  'credits': [
                    {'credit_id': 'example-grant'},
                  ],
                }
              : {'available': 0})
          as T;
    }
    expect(reply, 'UsageResetOutcome');
    redemptions.add(params);
    if (redemptions.length == 1) throw StateError('Test transport interrupted');
    return 'alreadyRedeemed' as T;
  }
}

void main() {
  testWidgets('usage switches providers and safely retries a confirmed reset', (
    tester,
  ) async {
    SharedPreferences.setMockInitialValues({});
    final prefs = await SharedPreferences.getInstance();
    final fixture = _UsageFixture();
    tester.view.physicalSize = const Size(390, 844);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: jamTheme('Midnight', Brightness.dark),
        home: Builder(
          builder: (context) => Scaffold(
            body: TextButton(
              onPressed: () => showDialog<void>(
                context: context,
                builder: (_) => UsageDialog(
                  session: fixture,
                  prefs: prefs,
                  machine: const Target(
                    'studio',
                    'Studio laptop',
                    'localhost',
                    22,
                    'fixture',
                  ),
                ),
              ),
              child: const Text('Open usage'),
            ),
          ),
        ),
      ),
    );
    Future<void> tap(String text) async {
      await tester.tap(find.text(text));
      await tester.pumpAndSettle();
    }

    await tap('Open usage');
    expect(find.bySemanticsLabel('Close'), findsNothing);
    expect(find.text('537.4 / 700 EUR'), findsOneWidget);
    expect(find.text('100%'), findsOneWidget);
    await tap('Codex');
    expect(find.text('85794 credits'), findsOneWidget);
    expect(find.text('74%'), findsOneWidget);
    expect(find.text('537.4 / 700 EUR'), findsNothing);
    await tap('Claude');
    await tap('Use reset…');
    expect(find.bySemanticsLabel('Close'), findsNothing);
    await tap('Cancel');
    expect(fixture.redemptions, isEmpty);
    await tap('Use reset…');
    await tap('Use reset');
    expect(
      find.text('The machine couldn’t confirm the reset.'),
      findsOneWidget,
    );
    await tap('Done');
    await tap('Open usage');
    await tap('Use reset…');
    await tap('Use reset');
    expect(fixture.redemptions, hasLength(2));
    expect(fixture.redemptions.first, fixture.redemptions.last);
    expect(fixture.redemptions.first['credit'], 'example-grant');
    expect(find.text('This reset was already used.'), findsOneWidget);
    await tap('Done');
  });
}
