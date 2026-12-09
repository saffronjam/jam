import 'package:flutter/services.dart';
import 'package:flutter_svg/flutter_svg.dart';
import 'package:material_ui/material_ui.dart';

const terminalFace = 'JetBrains Mono';
const palettes = ['Midnight', 'Warm', 'Night Owl', 'Afterglow'];

/// Desktop palette roles with a cooler Midnight shell on the phone.
ThemeData jamTheme(String palette, Brightness brightness) {
  final dark = brightness == Brightness.dark;
  final rgb = switch ((palette, dark)) {
    ('Warm', true) => [
      0x211e1c,
      0x272422,
      0xece6df,
      0xff9b45,
      0x78421e,
      0x46403d,
      0x976138,
    ],
    ('Warm', false) => [
      0xf8f5f2,
      0xf3eee9,
      0x302b27,
      0xa94f0a,
      0x934d20,
      0xd4cdc6,
      0xb78159,
    ],
    ('Night Owl', true) => [
      0x101010,
      0x080808,
      0xf2f2f2,
      0xc2c2c2,
      0x414141,
      0x343434,
      0x646464,
    ],
    ('Night Owl', false) => [
      0xf2f2f2,
      0xfcfcfc,
      0x242424,
      0x494949,
      0x484848,
      0xc9c9c9,
      0x777777,
    ],
    ('Afterglow', true) => [
      0x19152a,
      0x100d1c,
      0xf2eeff,
      0xaea4ff,
      0x514087,
      0x403553,
      0x806aaa,
    ],
    ('Afterglow', false) => [
      0xf1edfa,
      0xfbf9ff,
      0x28213c,
      0x514099,
      0x4b397e,
      0xc8bddc,
      0x796498,
    ],
    (_, false) => [
      0xf0f3fa,
      0xf8faff,
      0x202737,
      0x285db1,
      0x285db1,
      0xc9d3e6,
      0x6888bd,
    ],
    _ => [0x0e1522, 0x0b0e15, 0xe4e8f0, 0x8bb5f2, 0x344f76, 0x263249, 0x435981],
  };
  final [shell, surface, ink, accent, selection, border, focus] = rgb
      .map((v) => Color(0xff000000 | v))
      .toList();
  final muted = Color.lerp(shell, ink, dark ? .67 : .72)!;
  final panel = Color.lerp(surface, ink, dark ? .047 : .035)!;
  final colors = ColorScheme.fromSeed(seedColor: accent, brightness: brightness)
      .copyWith(
        surface: surface,
        onSurface: ink,
        onSurfaceVariant: muted,
        primary: accent,
        primaryContainer: selection,
        onPrimaryContainer: Colors.white,
        outline: focus,
        outlineVariant: border,
        surfaceContainer: panel,
        surfaceContainerHigh: panel,
        surfaceContainerHighest: Color.lerp(shell, ink, .09),
        surfaceTint: Colors.transparent,
      );
  const buttonShape = StadiumBorder();
  OutlineInputBorder input(Color color) => OutlineInputBorder(
    borderRadius: BorderRadius.circular(12),
    borderSide: BorderSide(color: color),
  );
  return ThemeData(
    colorScheme: colors,
    scaffoldBackgroundColor: shell,
    listTileTheme: ListTileThemeData(
      selectedTileColor: Color.lerp(
        palette == 'Midnight' && dark ? const Color(0xff10141d) : shell,
        accent,
        .10,
      ),
    ),
    dividerColor: border,
    dividerTheme: DividerThemeData(color: border, thickness: 1, space: 1),
    appBarTheme: AppBarTheme(
      backgroundColor: shell,
      foregroundColor: ink,
      systemOverlayStyle:
          (dark ? SystemUiOverlayStyle.light : SystemUiOverlayStyle.dark)
              .copyWith(
                statusBarColor: Colors.transparent,
                systemNavigationBarColor: shell,
                systemNavigationBarContrastEnforced: false,
                systemNavigationBarIconBrightness: dark
                    ? Brightness.light
                    : Brightness.dark,
              ),
      surfaceTintColor: Colors.transparent,
      scrolledUnderElevation: 0,
      elevation: 0,
      centerTitle: false,
      titleSpacing: 12,
      titleTextStyle: TextStyle(
        color: ink,
        fontSize: 19,
        fontWeight: FontWeight.w600,
      ),
    ),
    iconButtonTheme: IconButtonThemeData(
      style: IconButton.styleFrom(
        foregroundColor: muted,
        iconSize: 19,
        minimumSize: const Size(48, 48),
        shape: buttonShape,
      ),
    ),
    filledButtonTheme: FilledButtonThemeData(
      style: FilledButton.styleFrom(
        backgroundColor: selection,
        disabledBackgroundColor: Color.lerp(shell, selection, .48),
        disabledForegroundColor: muted,
        foregroundColor: Colors.white,
        minimumSize: const Size(48, 46),
        shape: buttonShape,
        textStyle: const TextStyle(fontWeight: FontWeight.w600, fontSize: 15),
      ),
    ),
    textButtonTheme: TextButtonThemeData(
      style: TextButton.styleFrom(shape: buttonShape),
    ),
    dialogTheme: DialogThemeData(
      barrierColor: Colors.black.withValues(alpha: .5),
      backgroundColor: shell,
      elevation: 0,
      surfaceTintColor: Colors.transparent,
      titleTextStyle: TextStyle(
        color: ink,
        fontSize: 16,
        fontWeight: FontWeight.w600,
      ),
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(20)),
    ),
    popupMenuTheme: PopupMenuThemeData(
      color: shell,
      surfaceTintColor: Colors.transparent,
      elevation: 4,
      shadowColor: Colors.black.withValues(alpha: .42),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(12),
        side: BorderSide(color: Color.lerp(shell, ink, .12)!),
      ),
      menuPadding: const EdgeInsets.symmetric(horizontal: 6, vertical: 4),
      position: PopupMenuPosition.under,
      labelTextStyle: WidgetStateProperty.resolveWith(
        (states) => TextStyle(
          color: states.contains(WidgetState.disabled) ? muted : ink,
          fontSize: 14,
          fontWeight: FontWeight.w400,
          letterSpacing: 0,
        ),
      ),
    ),
    inputDecorationTheme: InputDecorationTheme(
      filled: true,
      fillColor: surface,
      isDense: true,
      contentPadding: const EdgeInsets.symmetric(horizontal: 12, vertical: 13),
      border: input(border),
      enabledBorder: input(Colors.transparent),
      focusedBorder: input(accent)
          .copyWith(borderSide: BorderSide(color: accent, width: 2)),
      hintStyle: TextStyle(color: muted, fontSize: 14),
    ),
  );
}

Color? jamTint(String? name) {
  if (name != null && RegExp(r'^#[a-fA-F0-9]{6}$').hasMatch(name)) {
    return Color(int.parse('ff${name.substring(1)}', radix: 16));
  }
  return const {
    'blue': Color(0xff629ce8),
    'green': Color(0xff67ac7d),
    'orange': Color(0xffd7894f),
    'purple': Color(0xffa289d8),
    'red': Color(0xffd56c70),
    'yellow': Color(0xffc7a651),
    'pink': Color(0xffd282b3),
    'teal': Color(0xff4baba3),
  }[name];
}

Color tabFill(Color tint) {
  var fill = tint;
  while (fill.computeLuminance() > .18) {
    fill = Color.lerp(fill, Colors.black, .1)!;
  }
  return fill;
}

Duration jamMotion(BuildContext context, [int ms = 160]) =>
    MediaQuery.disableAnimationsOf(context)
    ? Duration.zero
    : Duration(milliseconds: ms);

class JamGlyph extends StatelessWidget {
  const JamGlyph(this.name, {super.key, this.color, this.size = 18});
  final String name;
  final Color? color;
  final double size;
  @override
  Widget build(BuildContext context) => SvgPicture.asset(
    'assets/$name.svg',
    width: size,
    height: size,
    excludeFromSemantics: true,
    colorFilter: ColorFilter.mode(
      color ?? Theme.of(context).colorScheme.onSurfaceVariant,
      BlendMode.srcIn,
    ),
  );
}

class JamIconButton extends StatelessWidget {
  const JamIconButton({
    super.key,
    required this.label,
    required this.icon,
    required this.onPressed,
    this.isSelected,
    this.selectedIcon,
  });
  final String label;
  final Widget icon;
  final VoidCallback? onPressed;
  final bool? isSelected;
  final Widget? selectedIcon;
  @override
  Widget build(BuildContext context) => Semantics(
    container: true,
    button: true,
    enabled: onPressed != null,
    selected: isSelected,
    excludeSemantics: true,
    onTap: onPressed,
    label: label,
    child: IconButton(
      icon: icon,
      onPressed: onPressed,
      isSelected: isSelected,
      selectedIcon: selectedIcon,
    ),
  );
}

class FieldLabel extends StatelessWidget {
  const FieldLabel(this.text, {super.key});
  final String text;
  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.only(bottom: 7),
    child: Text(
      text,
      style: TextStyle(
        color: Theme.of(context).colorScheme.onSurfaceVariant,
        fontSize: 13,
        fontWeight: FontWeight.w600,
      ),
    ),
  );
}

/// Keep the outgoing page stationary and slide the incoming, opaque page above it.
class JamPageRoute<T> extends PageRouteBuilder<T> {
  JamPageRoute({required WidgetBuilder builder, required BuildContext from})
    : super(
        transitionDuration: jamMotion(from, 200),
        reverseTransitionDuration: jamMotion(from, 180),
        pageBuilder: (context, animation, secondaryAnimation) =>
            builder(context),
        transitionsBuilder: (context, animation, secondaryAnimation, child) =>
            SlideTransition(
              position: animation.drive(
                Tween(
                  begin: const Offset(1, 0),
                  end: Offset.zero,
                ).chain(CurveTween(curve: Curves.easeOutCubic)),
              ),
              child: child,
            ),
      );
}
