import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'connection/target.dart';
import 'settings/appearance.dart';
import 'workspace/machine.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  final prefs = await SharedPreferences.getInstance();
  final appearance = Appearance(prefs);
  await appearance.syncLaunchMode();
  runApp(JamApp(TargetStore(prefs), appearance));
}

class JamApp extends StatelessWidget {
  const JamApp(this.store, this.appearance, {super.key});
  final TargetStore store;
  final Appearance appearance;
  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: appearance,
    builder: (context, _) => MaterialApp(
      title: 'Jam',
      debugShowCheckedModeBanner: false,
      theme: appearance.theme(Brightness.light),
      darkTheme: appearance.theme(Brightness.dark),
      themeMode: appearance.mode,
      builder: (context, navigator) => AnnotatedRegion<SystemUiOverlayStyle>(
        value: Theme.of(context).appBarTheme.systemOverlayStyle!,
        child: TooltipVisibility(visible: false, child: navigator!),
      ),
      home: MachinePage(store, appearance),
    ),
  );
}
