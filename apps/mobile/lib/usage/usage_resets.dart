import 'dart:convert';

import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:uuid/uuid.dart';

import '../connection/session.dart';
import '../design/jam_dialog.dart';

class UsageResets extends StatefulWidget {
  const UsageResets({
    super.key,
    required this.session,
    required this.prefs,
    required this.machineId,
    required this.provider,
    required this.profile,
    required this.account,
    required this.label,
    required this.refresh,
  });

  final JamSession session;
  final SharedPreferences prefs;
  final String machineId, provider, profile, account, label;
  final VoidCallback refresh;

  @override
  State<UsageResets> createState() => _UsageResetsState();
}

class _UsageResetsState extends State<UsageResets> {
  List<({String? id, String label})> offers = [];
  bool checking = true, busy = false, failed = false;
  String? feedback;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Map<String, String> get identity => {
    'profile': widget.profile,
    'account': widget.account,
  };

  Future<void> _load() async {
    setState(() {
      checking = true;
      failed = false;
    });
    try {
      final result = await widget.session.request<Map>({
        'UsageResetCredits': identity,
      }, 'UsageResetCredits');
      if (!mounted) return;
      final rows = result['credits'] as List?;
      final label = '${widget.provider} limit reset';
      final now = DateTime.now().millisecondsSinceEpoch ~/ 1000;
      setState(() {
        offers = [
          if ((result['available'] as int) > 0)
            if (rows == null)
              (id: null, label: label)
            else
              for (final r in rows.whereType<Map>())
                if (r['expires_at'] == null || r['expires_at'] > now)
                  (
                    id: r['credit_id'] as String,
                    label: r['title'] as String? ?? label,
                  ),
        ];
      });
    } catch (_) {
      if (mounted) {
        setState(() {
          offers = [];
          failed = true;
        });
      }
    } finally {
      if (mounted) setState(() => checking = false);
    }
  }

  Future<void> _confirm(String? credit) async {
    if (busy) return;
    final yes = await showDialog<bool>(
      context: context,
      builder: (ctx) => JamDialog(
        title: 'Use ${widget.provider} reset?',
        body: Text('Use one limit reset for ${widget.label}?'),
        actions: [
          JamSecondaryButton('Cancel', () => Navigator.pop(ctx, false)),
          FilledButton(
            onPressed: () => Navigator.pop(ctx, true),
            child: const Text('Use reset'),
          ),
        ],
      ),
    );
    if (!mounted || yes != true || busy) return;
    setState(() {
      busy = true;
      feedback = null;
    });
    final prefs = widget.prefs, session = widget.session;
    final key =
        'usage.reset.${jsonEncode([widget.machineId, widget.profile, widget.account, credit])}';
    final request = {...identity, 'credit': credit};
    try {
      final attempt = prefs.getString(key) ?? const Uuid().v4();
      // Retain the same attempt if the reply is lost, including across app restarts.
      if (!await prefs.setString(key, attempt)) {
        throw StateError('Could not save reset attempt');
      }
      final outcome = await session.request<String>({
        'RedeemUsageReset': {...request, 'attempt': attempt},
      }, 'UsageResetOutcome');
      final message = switch (outcome) {
        'reset' => 'Limit reset applied.',
        'alreadyRedeemed' => 'This reset was already used.',
        'noCredit' => 'No free resets remain.',
        'nothingToReset' => 'No usage window needs a reset yet.',
        'cooldown' => 'A reset was used recently. Try again later.',
        'ineligible' => 'This account is ineligible for a reset.',
        'unavailable' => 'Free resets are unavailable.',
        _ => throw const FormatException('Unknown reset outcome'),
      };
      await prefs.remove(key);
      if (!mounted) return;
      setState(() => feedback = message);
      widget.refresh();
    } catch (_) {
      if (mounted) {
        setState(() => feedback = 'The machine couldn’t confirm the reset.');
      }
    } finally {
      if (mounted) {
        setState(() => busy = false);
        await _load();
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    if (!checking && !failed && offers.isEmpty && feedback == null) {
      return const SizedBox.shrink();
    }
    return Padding(
      padding: const EdgeInsets.only(top: 12),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const Divider(),
          const SizedBox(height: 8),
          if (feedback != null) Text(feedback!),
          if (checking)
            const Text('Checking reset availability…')
          else if (failed)
            Row(
              children: [
                const Expanded(child: Text('Reset availability unknown')),
                TextButton(onPressed: _load, child: const Text('Retry')),
              ],
            )
          else
            for (final offer in offers)
              Row(
                children: [
                  Expanded(child: Text(offer.label)),
                  JamSecondaryButton(
                    busy ? 'Applying…' : 'Use reset…',
                    busy ? null : () => _confirm(offer.id),
                  ),
                ],
              ),
        ],
      ),
    );
  }
}
