import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../connection/session.dart';
import '../connection/target.dart';
import '../design/jam_dialog.dart';
import '../design/jam_style.dart';
import 'usage_resets.dart';

class UsageDialog extends StatefulWidget {
  const UsageDialog({
    super.key,
    required this.session,
    required this.machine,
    required this.prefs,
  });

  final JamSession session;
  final Target machine;
  final SharedPreferences prefs;

  @override
  State<UsageDialog> createState() => _UsageDialogState();
}

class _UsageDialogState extends State<UsageDialog> {
  String provider = 'claude';
  List<Map>? reports;
  Timer? timer;
  bool loading = false, failed = false;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    if (loading) return;
    loading = true;
    timer?.cancel();
    try {
      final result = await widget.session.request<List>(
        'AgentUsage',
        'AgentUsage',
      );
      if (!mounted) return;
      setState(() {
        reports = result.whereType<Map>().toList();
        failed = false;
      });
    } catch (_) {
      if (mounted) setState(() => failed = true);
    } finally {
      loading = false;
      if (mounted) timer = Timer(const Duration(seconds: 5), _load);
    }
  }

  @override
  void dispose() {
    timer?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final name = provider == 'claude' ? 'Claude' : 'Codex';
    final accounts = <String, Map>{};
    for (final report in reports ?? <Map>[]) {
      if (report['provider'] != provider) continue;
      final key = report['account_key'] ?? report['profile_key'];
      if (key is! String) continue;
      final previous = accounts[key];
      if (previous == null ||
          (report['last_success_at'] ?? 0) >
              (previous['last_success_at'] ?? 0)) {
        accounts[key] = report;
      }
    }
    return JamDialog(
      title: 'Usage',
      body: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          SegmentedButton<String>(
            segments: const [
              ButtonSegment(value: 'claude', label: Text('Claude')),
              ButtonSegment(value: 'codex', label: Text('Codex')),
            ],
            selected: {provider},
            onSelectionChanged: (value) =>
                setState(() => provider = value.single),
            showSelectedIcon: false,
            expandedInsets: EdgeInsets.zero,
            style: SegmentedButton.styleFrom(
              minimumSize: const Size(48, 44),
              backgroundColor: colors.surface,
              foregroundColor: colors.onSurface,
              selectedBackgroundColor: colors.primaryContainer,
              selectedForegroundColor: colors.onPrimaryContainer,
              side: BorderSide(color: colors.outlineVariant),
            ),
          ),
          const SizedBox(height: 16),
          AnimatedSize(
            duration: jamMotion(context),
            alignment: Alignment.topCenter,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (failed)
                  Text('Couldn’t read usage from ${widget.machine.name}.')
                else if (reports == null)
                  const Text('Reading usage…')
                else if (accounts.isEmpty)
                  Text('No $name usage reported by ${widget.machine.name}.'),
                for (final r in accounts.values)
                  _Report(
                    key: ValueKey((
                      provider,
                      r['profile_key'],
                      r['account_key'],
                    )),
                    report: r,
                    provider: name,
                    machine: widget.machine,
                    session: widget.session,
                    prefs: widget.prefs,
                    refresh: _load,
                  ),
              ],
            ),
          ),
        ],
      ),
      actions: [JamSecondaryButton('Done', () => Navigator.pop(context))],
    );
  }
}

String _time(BuildContext context, int seconds) {
  final date = DateTime.fromMillisecondsSinceEpoch(seconds * 1000);
  final local = MaterialLocalizations.of(context);
  final time = local.formatTimeOfDay(
    TimeOfDay.fromDateTime(date),
    alwaysUse24HourFormat: MediaQuery.alwaysUse24HourFormatOf(context),
  );
  return '${local.formatCompactDate(date)} $time';
}

String _number(num value) =>
    value == value.round() ? value.toInt().toString() : value.toString();

class _Report extends StatelessWidget {
  const _Report({
    super.key,
    required this.report,
    required this.provider,
    required this.machine,
    required this.session,
    required this.prefs,
    required this.refresh,
  });

  final Map report;
  final String provider;
  final Target machine;
  final JamSession session;
  final SharedPreferences prefs;
  final VoidCallback refresh;

  @override
  Widget build(BuildContext context) {
    final account = report['account_label'] as String?;
    final windows = (report['windows'] as List? ?? []).whereType<Map>();
    final extra = report['extra'] as Map?;
    final used = extra?['used'] as num?, limit = extra?['limit'] as num?;
    final balance = extra?['balance'] as num?;
    final updated = report['last_success_at'] as int?;
    final error = report['error'] as String?;
    final unit = extra?['unit'] ?? '';
    final muted = Theme.of(context).colorScheme.onSurfaceVariant;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          account ?? machine.name,
          style: const TextStyle(fontWeight: FontWeight.w600),
        ),
        const SizedBox(height: 8),
        const Divider(),
        for (final window in windows)
          _Meter(
            label: window['label'],
            percent: window['percent'],
            detail: switch (window['resets_at']) {
              final int t =>
                '${t <= DateTime.now().millisecondsSinceEpoch ~/ 1000 ? "Last reported reset" : "Resets"} ${_time(context, t)}',
              _ => 'Reset time unavailable',
            },
          ),
        if (used != null && limit != null && limit > 0)
          _Meter(
            label: extra!['label'],
            percent: 100 * used / limit,
            detail: '${_number(used)} / ${_number(limit)} $unit',
          )
        else if (used != null)
          _Note('${extra!['label']} · ${_number(used)} $unit'),
        if (balance != null) _Note('${_number(balance)} $unit'),
        if (error != null)
          _Note(error.startsWith('Sign in') ? 'Login required' : error)
        else if (windows.isEmpty && extra == null)
          _Note(
            report['checking'] == true
                ? 'Reading usage…'
                : 'No usage limits reported',
          ),
        if (report['account_key'] is String && report['profile_key'] is String)
          UsageResets(
            session: session,
            prefs: prefs,
            machineId: machine.id,
            provider: provider,
            profile: report['profile_key'],
            account: report['account_key'],
            label: account ?? machine.name,
            refresh: refresh,
          ),
        if (updated != null)
          Padding(
            padding: const EdgeInsets.only(top: 10, bottom: 4),
            child: Text(
              'Updated ${_time(context, updated)}',
              style: TextStyle(fontSize: 12, color: muted),
            ),
          ),
      ],
    );
  }
}

class _Note extends StatelessWidget {
  const _Note(this.text);
  final String text;
  @override
  Widget build(BuildContext context) =>
      Padding(padding: const EdgeInsets.only(top: 12), child: Text(text));
}

class _Meter extends StatelessWidget {
  const _Meter({
    required this.label,
    required this.percent,
    required this.detail,
  });
  final String label, detail;
  final num? percent;
  @override
  Widget build(BuildContext context) {
    final c = Theme.of(context).colorScheme;
    final p = percent;
    final text = p == null ? '—' : '${p.round()}%';
    return Semantics(
      label: '$label, $text, $detail',
      excludeSemantics: true,
      child: Padding(
        padding: const EdgeInsets.only(top: 12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              children: [
                Expanded(
                  child: Text(
                    label,
                    style: TextStyle(
                      fontSize: 12,
                      fontFamily: terminalFace,
                      color: c.onSurfaceVariant,
                    ),
                  ),
                ),
                Text(
                  text,
                  style: const TextStyle(
                    fontSize: 12,
                    fontFamily: terminalFace,
                  ),
                ),
              ],
            ),
            const SizedBox(height: 5),
            TweenAnimationBuilder<double>(
              tween: Tween(end: ((p ?? 0) / 100).clamp(0, 1).toDouble()),
              duration: jamMotion(context, 220),
              builder: (_, value, _) => LinearProgressIndicator(
                value: value,
                minHeight: 6,
                borderRadius: BorderRadius.circular(4),
                color: p != null && p >= 100
                    ? c.error
                    : p != null && p > 90
                    ? const Color(0xffcb9038)
                    : c.onSurface,
                backgroundColor: c.surfaceContainerHighest,
                stopIndicatorColor: Colors.transparent,
                trackGap: 0,
              ),
            ),
            const SizedBox(height: 4),
            Text(
              detail,
              style: TextStyle(fontSize: 12, color: c.onSurfaceVariant),
            ),
          ],
        ),
      ),
    );
  }
}
