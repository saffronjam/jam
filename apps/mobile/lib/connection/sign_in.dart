import 'package:material_ui/material_ui.dart';

import '../design/jam_dialog.dart';

class SignInPrompt extends StatefulWidget {
  const SignInPrompt(this.label, this.obscure, {super.key});
  final String label;
  final bool obscure;
  @override
  State<SignInPrompt> createState() => _SignInPromptState();
}

class _SignInPromptState extends State<SignInPrompt> {
  final entry = TextEditingController();
  @override
  void dispose() {
    entry.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return JamDialog(
      title: 'Sign in',
      body: TextField(
        controller: entry,
        autofocus: true,
        obscureText: widget.obscure,
        autocorrect: false,
        enableSuggestions: false,
        decoration: InputDecoration(hintText: widget.label),
        onSubmitted: (s) => Navigator.pop(context, s),
      ),
      actions: [
        JamSecondaryButton('Cancel', () => Navigator.pop(context)),
        FilledButton(
          onPressed: () => Navigator.pop(context, entry.text),
          child: const Text('Continue'),
        ),
      ],
    );
  }
}
