import 'package:material_ui/material_ui.dart';

import 'jam_style.dart';

class JamDialog extends StatelessWidget {
  const JamDialog({
    super.key,
    required this.title,
    required this.body,
    required this.actions,
    this.busy = false,
    this.onBack,
  });

  final String title;
  final Widget body;
  final List<Widget> actions;
  final bool busy;
  final VoidCallback? onBack;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return PopScope(
      canPop: !busy,
      child: Dialog(
        insetPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 10),
        constraints: const BoxConstraints(maxWidth: 440),
        child: SingleChildScrollView(
          padding: const EdgeInsets.fromLTRB(16, 4, 16, 14),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              ConstrainedBox(
                constraints: const BoxConstraints(minHeight: 48),
                child: Row(
                  children: [
                    if (onBack != null)
                      JamIconButton(
                        label: 'Back',
                        icon: const Icon(Icons.arrow_back),
                        onPressed: busy ? null : onBack,
                      ),
                    Expanded(
                      child: Semantics(
                        header: true,
                        child: Text(
                          title,
                          textAlign: TextAlign.center,
                          style: theme.dialogTheme.titleTextStyle,
                        ),
                      ),
                    ),
                    if (onBack != null) const SizedBox(width: 48),
                  ],
                ),
              ),
              const SizedBox(height: 8),
              body,
              const SizedBox(height: 22),
              OverflowBar(
                alignment: MainAxisAlignment.end,
                overflowAlignment: OverflowBarAlignment.end,
                spacing: 8,
                overflowSpacing: 4,
                children: actions,
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class JamSecondaryButton extends StatelessWidget {
  const JamSecondaryButton(this.label, this.onPressed, {super.key});
  final String label;
  final VoidCallback? onPressed;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    return FilledButton(
      onPressed: onPressed,
      style: FilledButton.styleFrom(
        backgroundColor: colors.surfaceContainerHighest,
        foregroundColor: colors.onSurface,
      ),
      child: Text(label),
    );
  }
}
