import 'package:material_ui/material_ui.dart';

import '../design/jam_style.dart';
import '../design/jam_dialog.dart';
import 'target.dart';

class HostKeyReview extends StatelessWidget {
  const HostKeyReview(
    this.target,
    this.type,
    this.fingerprint,
    this.previous, {
    super.key,
  });
  final Target target;
  final String type, fingerprint;
  final String? previous;

  @override
  Widget build(BuildContext context) {
    final c = Theme.of(context).colorScheme;
    Widget block(String label, String algorithm, String value) => Padding(
      padding: const EdgeInsets.only(top: 18),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          FieldLabel(label),
          Container(
            padding: const EdgeInsets.all(12),
            decoration: BoxDecoration(
              color: c.surface,
              border: Border.all(color: c.outlineVariant),
              borderRadius: BorderRadius.circular(12),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  algorithm,
                  style: TextStyle(
                    color: c.onSurfaceVariant,
                    fontFamily: terminalFace,
                    fontSize: 12,
                  ),
                ),
                const SizedBox(height: 5),
                SelectableText(
                  value,
                  style: const TextStyle(
                    fontFamily: terminalFace,
                    fontSize: 14,
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    );
    final stored = previous?.split(' ');
    return JamDialog(
      title: previous == null ? 'Trust this machine?' : 'Host key changed',
      body: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            target.name,
            style: const TextStyle(fontSize: 17, fontWeight: FontWeight.w600),
          ),
          const SizedBox(height: 3),
          Text(
            target.endpoint,
            style: TextStyle(
              fontSize: 13,
              fontFamily: terminalFace,
              color: c.onSurfaceVariant,
            ),
          ),
          const SizedBox(height: 14),
          Text(
            previous == null ? 'Verify this fingerprint before connecting.' : 'Verify the new fingerprint before replacing the trusted key.',
          ),
          if (stored != null)
            block('Previously trusted', stored.first, stored.skip(1).join(' ')),
          block(
            previous == null ? 'Host fingerprint' : 'New fingerprint',
            type,
            fingerprint,
          ),
        ],
      ),
      actions: [
        JamSecondaryButton('Cancel', () => Navigator.pop(context, false)),
        FilledButton(
          onPressed: () => Navigator.pop(context, true),
          child: Text(previous == null ? 'Trust' : 'Trust new key'),
        ),
      ],
    );
  }
}
