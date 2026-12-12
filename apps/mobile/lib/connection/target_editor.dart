import 'package:dartssh2/dartssh2.dart';
import 'package:file_selector/file_selector.dart';
import 'package:material_ui/material_ui.dart';

import '../design/jam_style.dart';

import '../design/jam_dialog.dart';
import 'target.dart';

typedef TargetEdit = ({Target target, bool connectionChanged});

class TargetEditor extends StatefulWidget {
  const TargetEditor(this.store, {super.key, this.target});
  final TargetStore store;
  final Target? target;
  @override
  State<TargetEditor> createState() => _TargetEditorState();
}

class _TargetEditorState extends State<TargetEditor> {
  late final name = TextEditingController(text: widget.target?.name);
  late final destination = TextEditingController(text: widget.target?.endpoint);
  final user = TextEditingController();
  final port = TextEditingController();
  final details = GlobalKey<FormState>();
  SshDestination? parsed;
  String? initialKey, key, error;
  bool ready = false, saving = false;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    try {
      if (widget.target != null) {
        initialKey = await widget.store.privateKey(widget.target!);
      }
      if (mounted) {
        setState(() {
          key = initialKey;
          ready = true;
        });
      }
    } catch (_) {
      if (mounted) {
        setState(
          () => error =
              'Couldn’t open the saved key. Close this dialog and try again.',
        );
      }
    }
  }

  Future<void> _import() async {
    try {
      final file = await openFile();
      if (file == null) return;
      if (await file.length() > 262144) throw const FormatException();
      final pem = await file.readAsString();
      if (!SSHKeyPair.isEncryptedPem(pem)) SSHKeyPair.fromPem(pem);
      if (mounted) {
        setState(() {
          key = pem;
          error = null;
        });
      }
    } catch (_) {
      if (mounted) {
        setState(() => error = 'Choose an OpenSSH or PEM private key.');
      }
    }
  }

  void _continue() {
    if (!ready || name.text.trim().isEmpty || destination.text.trim().isEmpty) {
      return;
    }
    try {
      final address = parseDestination(destination.text);
      FocusScope.of(context).unfocus();
      setState(() {
        parsed = address;
        user.text = address.user;
        port.text = address.port.toString();
        error = null;
      });
    } on FormatException catch (e) {
      setState(() => error = e.message);
    }
  }

  Future<void> _save() async {
    if (saving || !details.currentState!.validate()) return;
    final target = Target(
      widget.target?.id ?? Target.newId(),
      name.text.trim(),
      parsed!.host,
      int.parse(port.text.trim()),
      user.text.trim(),
    );
    setState(() => saving = true);
    try {
      if (key != initialKey) await widget.store.setKey(target, key);
      final targets = widget.store.read();
      final index = targets.indexWhere((v) => v.id == target.id);
      if (index < 0) {
        targets.add(target);
      } else {
        targets[index] = target;
      }
      try {
        await widget.store.save(targets);
      } catch (_) {
        if (key != initialKey) await widget.store.setKey(target, initialKey);
        rethrow;
      }
      if (mounted) {
        Navigator.pop(context, (
          target: target,
          connectionChanged:
              widget.target?.endpoint != target.endpoint || key != initialKey,
        ));
      }
    } catch (_) {
      if (mounted) {
        setState(() {
          error = 'Couldn’t save this machine. Try again.';
          saving = false;
        });
      }
    }
  }

  @override
  void dispose() {
    for (final controller in [name, destination, user, port]) {
      controller.dispose();
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final next = parsed != null;
    final canContinue =
        ready &&
        name.text.trim().isNotEmpty &&
        destination.text.trim().isNotEmpty;
    return JamDialog(
      busy: saving,
      onBack: next
          ? () => setState(() {
              parsed = null;
              error = null;
            })
          : null,
      title: widget.target == null ? 'Add Machine' : 'Edit Machine',
      body: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (!next) ...[
            TextField(
              controller: name,
              autofocus: true,
              textInputAction: TextInputAction.next,
              decoration: const InputDecoration(hintText: 'Name'),
              onChanged: (_) => setState(() {}),
            ),
            const SizedBox(height: 8),
            TextField(
              controller: destination,
              autocorrect: false,
              enableSuggestions: false,
              decoration: const InputDecoration(
                hintText: 'SSH destination, e.g. dev@dev-server',
              ),
              onChanged: (_) => setState(() {
                if (ready) error = null;
              }),
              onSubmitted: (_) => _continue(),
            ),
          ] else
            Form(
              key: details,
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Text(
                    name.text.trim(),
                    style: const TextStyle(fontWeight: FontWeight.w600),
                  ),
                  Text(
                    destination.text.trim(),
                    style: TextStyle(color: colors.onSurfaceVariant),
                  ),
                  const SizedBox(height: 16),
                  if (parsed!.user.isEmpty) ...[
                    TextFormField(
                      controller: user,
                      autocorrect: false,
                      enableSuggestions: false,
                      decoration: const InputDecoration(
                        labelText: 'SSH username',
                      ),
                      textInputAction: TextInputAction.next,
                      validator: (v) => (v ?? '').trim().isEmpty
                          ? 'Enter your SSH username.'
                          : null,
                    ),
                    const SizedBox(height: 12),
                  ],
                  TextFormField(
                    controller: port,
                    keyboardType: TextInputType.number,
                    decoration: const InputDecoration(labelText: 'Port'),
                    validator: (v) {
                      final value =
                          int.tryParse(v?.trim() ?? '', radix: 10) ?? 0;
                      return value < 1 || value > 65535
                          ? 'Use a port between 1 and 65535.'
                          : null;
                    },
                  ),
                  const SizedBox(height: 8),
                  Row(
                    children: [
                      Flexible(
                        child: TextButton.icon(
                          onPressed: saving ? null : _import,
                          icon: const Icon(Icons.key, size: 17),
                          label: Text(
                            key == null
                                ? 'Import private key…'
                                : 'Replace private key…',
                          ),
                        ),
                      ),
                      if (key != null)
                        JamIconButton(
                          label: 'Remove private key',
                          icon: const Icon(Icons.close),
                          onPressed: saving
                              ? null
                              : () => setState(() => key = null),
                        ),
                    ],
                  ),
                ],
              ),
            ),
          if (error != null)
            Padding(
              padding: const EdgeInsets.only(top: 8),
              child: Semantics(
                liveRegion: true,
                child: Text(error!, style: TextStyle(color: colors.error)),
              ),
            ),
        ],
      ),
      actions: [
        JamSecondaryButton(
          'Cancel',
          saving ? null : () => Navigator.pop(context),
        ),
        FilledButton(
          onPressed: next
              ? (saving ? null : _save)
              : (canContinue ? _continue : null),
          child: Text(
            next
                ? widget.target == null
                      ? 'Add'
                      : 'Save'
                : 'Continue',
          ),
        ),
      ],
    );
  }
}
