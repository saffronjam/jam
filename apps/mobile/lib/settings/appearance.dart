import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../design/jam_style.dart';

class Appearance extends ChangeNotifier {
  Appearance(this.prefs);
  final SharedPreferences prefs;
  String get palette => prefs.getString('palette') ?? 'Midnight';
  ThemeMode get mode => ThemeMode.values.firstWhere(
    (m) => m.name == prefs.getString('mode'),
    orElse: () => ThemeMode.system,
  );
  double get size => (prefs.getDouble('terminalFontSize') ?? 14).clamp(10, 24);

  Future<void> syncLaunchMode() async {
    if (defaultTargetPlatform == TargetPlatform.android) {
      const channel = MethodChannel('dev.saffronjam.jam_mobile/appearance');
      await channel.invokeMethod<void>('setColorMode', mode.name);
    }
  }

  Future<void> change(String key, Object value) async {
    if (value is double) {
      await prefs.setDouble(key, value);
    } else {
      await prefs.setString(key, value as String);
    }
    notifyListeners();
    if (key == 'mode') await syncLaunchMode();
  }

  ThemeData theme(Brightness brightness) => jamTheme(palette, brightness);
}

class AppearancePage extends StatelessWidget {
  const AppearancePage(this.settings, {super.key});
  final Appearance settings;
  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: settings,
    builder: (context, _) {
      final colors = Theme.of(context).colorScheme;
      return Scaffold(
        appBar: AppBar(
          leading: JamIconButton(
            label: 'Back',
            onPressed: () => Navigator.maybePop(context),
            icon: const Icon(Icons.arrow_back),
          ),
          title: const Text('Appearance'),
        ),
        body: SafeArea(
          top: false,
          child: ListView(
            padding: const EdgeInsets.fromLTRB(18, 18, 18, 24),
            children: [
              const FieldLabel('Jam theme'),
              LayoutBuilder(
                builder: (context, box) {
                  final single =
                      box.maxWidth < 280 ||
                      MediaQuery.textScalerOf(context).scale(14) > 24;
                  final width = single ? box.maxWidth : (box.maxWidth - 10) / 2;
                  return Wrap(
                    spacing: 10,
                    runSpacing: 10,
                    children: [
                      for (final name in palettes)
                        SizedBox(
                          width: width,
                          child: _PaletteSample(
                            name,
                            settings.palette == name,
                            () => settings.change('palette', name),
                          ),
                        ),
                    ],
                  );
                },
              ),
              const SizedBox(height: 24),
              const FieldLabel('Color mode'),
              SegmentedButton<ThemeMode>(
                segments: const [
                  ButtonSegment(value: ThemeMode.system, label: Text('System')),
                  ButtonSegment(value: ThemeMode.light, label: Text('Light')),
                  ButtonSegment(value: ThemeMode.dark, label: Text('Dark')),
                ],
                selected: {settings.mode},
                onSelectionChanged: (value) =>
                    settings.change('mode', value.single.name),
                showSelectedIcon: false,
                expandedInsets: EdgeInsets.zero,
                style: SegmentedButton.styleFrom(
                  minimumSize: const Size(48, 48),
                  padding: const EdgeInsets.symmetric(horizontal: 6),
                  backgroundColor: colors.surface,
                  foregroundColor: colors.onSurface,
                  selectedBackgroundColor: colors.primaryContainer,
                  selectedForegroundColor: colors.onPrimaryContainer,
                  side: BorderSide(color: colors.outlineVariant),
                ),
              ),
              const SizedBox(height: 24),
              const Divider(),
              const SizedBox(height: 20),
              Row(
                children: [
                  const Expanded(
                    child: Text(
                      'Terminal text',
                      style: TextStyle(
                        fontSize: 16,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ),
                  for (final step in [-1, 1]) ...[
                    if (step == 1)
                      Text(
                        '${settings.size.round()} pt',
                        style: TextStyle(
                          fontFamily: terminalFace,
                          fontSize: 13,
                          color: colors.onSurfaceVariant,
                        ),
                      ),
                    JamIconButton(
                      label: step < 0
                          ? 'Decrease text size'
                          : 'Increase text size',
                      icon: Icon(step < 0 ? Icons.remove : Icons.add),
                      onPressed:
                          (settings.size + step).clamp(10, 24) == settings.size
                          ? null
                          : () => settings.change(
                              'terminalFontSize',
                              settings.size + step,
                            ),
                    ),
                  ],
                ],
              ),
              Container(
                padding: const EdgeInsets.all(14),
                decoration: BoxDecoration(
                  color: colors.surface,
                  border: Border.all(color: colors.outlineVariant),
                  borderRadius: BorderRadius.circular(8),
                ),
                child: Text(
                  '~/workspace  ❯ ▏',
                  style: TextStyle(
                    fontFamily: terminalFace,
                    color: colors.onSurface,
                    fontSize: settings.size,
                  ),
                ),
              ),
            ],
          ),
        ),
      );
    },
  );
}

class _PaletteSample extends StatelessWidget {
  const _PaletteSample(this.name, this.selected, this.choose);
  final String name;
  final bool selected;
  final VoidCallback choose;
  @override
  Widget build(BuildContext context) {
    final theme = jamTheme(name, Theme.of(context).brightness),
        c = theme.colorScheme;
    final active = Theme.of(context).colorScheme;
    return Semantics(
      selected: selected,
      button: true,
      label: name,
      onTap: choose,
      child: ExcludeSemantics(
        child: Material(
          color: theme.scaffoldBackgroundColor,
          clipBehavior: Clip.antiAlias,
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(8),
            side: BorderSide(
              color: selected ? active.primary : c.outlineVariant,
              width: selected ? 2 : 1,
            ),
          ),
          child: InkWell(
            onTap: choose,
            child: Padding(
              padding: const EdgeInsets.all(10),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Row(
                    children: [
                      Expanded(
                        child: Text(
                          name,
                          style: TextStyle(
                            fontSize: 15,
                            fontWeight: FontWeight.w600,
                            color: c.onSurface,
                          ),
                        ),
                      ),
                      if (selected)
                        Icon(Icons.check, size: 16, color: c.primary),
                    ],
                  ),
                  const SizedBox(height: 10),
                  Container(
                    decoration: BoxDecoration(
                      color: c.surface,
                      borderRadius: BorderRadius.circular(4),
                      border: Border.all(color: c.outlineVariant),
                    ),
                    padding: const EdgeInsets.all(6),
                    child: Text(
                      '❯ pwd',
                      style: TextStyle(
                        fontFamily: terminalFace,
                        fontSize: 12,
                        color: c.onSurface,
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
