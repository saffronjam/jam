import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:jam_mobile/settings/appearance.dart';
import 'package:shared_preferences/shared_preferences.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('syncs the saved color mode and subsequent edits to Android', () async {
    debugDefaultTargetPlatformOverride = TargetPlatform.android;
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
    SharedPreferences.setMockInitialValues({'mode': 'dark'});
    final appearance = Appearance(await SharedPreferences.getInstance());
    const channel = MethodChannel('dev.saffronjam.jam_mobile/appearance');
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    final modes = <String>[];
    messenger.setMockMethodCallHandler(channel, (call) async {
      expect(call.method, 'setColorMode');
      modes.add(call.arguments as String);
      return null;
    });
    addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
    await appearance.syncLaunchMode();
    await appearance.change('palette', 'Warm');
    await appearance.change('mode', 'light');
    await appearance.change('mode', 'system');
    expect(modes, ['dark', 'light', 'system']);
  });
}
