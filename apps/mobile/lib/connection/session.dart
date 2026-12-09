import 'dart:async';
import 'dart:convert';
import 'dart:typed_data';

import 'package:dartssh2/dartssh2.dart';

import 'connection_issue.dart';
import 'protocol.dart';
import 'target.dart';

typedef VerifyKey = Future<bool> Function(
  String type,
  String fingerprint,
  String? previous,
);
typedef AskSecret = Future<String?> Function(
  String label,
  bool obscure,
  bool reusable,
);

class JamSession {
  JamSession._(this.client, this.path);
  final SSHClient client;
  Future<void> get done => client.done;
  final String path;
  final String _identity = Target.newId();
  final _channels = <JamChannel>{};
  JamChannel? _input;
  bool _closed = false;
  int _pending = 0;
  static const timeout = Duration(seconds: 12);
  static const _resolve =
      r'''if [ "$(uname -s)" = Darwin ]; then d=${XDG_RUNTIME_DIR:-$(getconf DARWIN_USER_TEMP_DIR)}; else d=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}; fi; printf '%s\n' "${JAM_SOCKET:-${d%/}/jam-$(id -u)/jamd.sock}"''';

  static Future<JamSession> connect(
    Target target,
    TargetStore store,
    VerifyKey verify,
    AskSecret prompt,
    void Function(void Function()) onTransport,
  ) async {
    final pem = await store.privateKey(target);
    String? passphrase;
    if (pem != null && SSHKeyPair.isEncryptedPem(pem)) {
      passphrase = await prompt('Private key passphrase', true, true);
      if (passphrase == null) throw const ConnectionCancelled();
    }
    final keys = pem == null
        ? <SSHKeyPair>[]
        : SSHKeyPair.fromPem(pem, passphrase);
    final socket = await SSHSocket.connect(
      target.host,
      target.port,
      timeout: timeout,
    );
    var cancelled = false;
    late final SSHClient client;
    Future<String?> ask(String label, bool obscure, bool reusable) async {
      if (cancelled) return null;
      final value = await prompt(label, obscure, reusable);
      if (value == null) {
        cancelled = true;
        client.close();
      }
      return value;
    }

    client = SSHClient(
      socket,
      username: target.user,
      identities: keys,
      onVerifyHostKey: (type, bytes) async {
        final fingerprint = utf8.decode(bytes);
        final known = await store.secrets.read(key: target.pinKey);
        final pin = '$type $fingerprint';
        if (known == pin) return true;
        if (!await verify(type, fingerprint, known)) {
          cancelled = true;
          return false;
        }
        await store.secrets.write(key: target.pinKey, value: pin);
        return true;
      },
      onPasswordRequest: () => ask('Password...', true, true),
      onUserInfoRequest: (challenge) async {
        final answers = <String>[];
        for (final p in challenge.prompts) {
          final response = await ask(
            [
              challenge.instruction,
              p.promptText,
            ].where((s) => s.isNotEmpty).join('\n'),
            !p.echo,
            false,
          );
          if (response == null) return null;
          answers.add(response);
        }
        return answers;
      },
    );
    onTransport(client.close);
    try {
      await client.authenticated.timeout(const Duration(minutes: 3));
      final result = await client.runWithResult(_resolve).timeout(timeout);
      final path = utf8.decode(result.stdout).trim();
      if (result.exitCode != 0 ||
          !path.startsWith('/') ||
          path.contains(RegExp(r'[\r\n\x00]'))) {
        throw ConnectionIssue.jamUnavailable;
      }
      final session = JamSession._(client, path);
      final input = await session.open('InputStream');
      if (await input.next().timeout(timeout) != 'Ok') {
        throw ConnectionIssue.jamUnavailable;
      }
      session._input = input;
      return session;
    } catch (_) {
      client.close();
      if (cancelled) throw const ConnectionCancelled();
      rethrow;
    }
  }

  Future<JamChannel> open(Object request) async {
    if (_closed) throw StateError('Disconnected');
    final socket = await client.forwardLocalUnix(path).timeout(timeout);
    final channel = JamChannel(socket);
    _channels.add(channel);
    try {
      if (_closed) throw StateError('Disconnected');
      final hello = await channel.next().timeout(timeout);
      if (hello is! Map || hello['Hello'] != jamVersion) {
        throw ConnectionIssue.incompatible;
      }
      channel.send({
        'Client': {'client': _identity, 'request': request},
      });
      return channel;
    } catch (_) {
      release(channel);
      rethrow;
    }
  }

  Future<Map> renameWorkspace(String workspace, String name) =>
      _workspaceState({
        'RenameWorkspace': {'workspace': workspace, 'name': name},
      });

  Future<Map> tintWorkspace(String workspace, String color) => _workspaceState({
    'TintWorkspace': {'workspace': workspace, 'color': color},
  });

  Future<Map> state() => _workspaceState('State');

  Future<T> request<T>(Object request, String reply) async {
    final channel = await open(request);
    try {
      final message = await channel.next().timeout(timeout);
      if (message is Map && message[reply] is T) return message[reply] as T;
      throw FormatException('Unexpected Jam reply for $reply');
    } finally {
      release(channel);
    }
  }

  Future<Map> _workspaceState(Object command) => request<Map>(command, 'State');

  Future<void> _replies = Future.value();
  Future<void> write(Object request) {
    final channel = _input;
    if (_closed || channel == null || _pending >= 128) {
      return Future.error(StateError('Terminal input unavailable'));
    }
    channel.send({
      'Client': {'client': _identity, 'request': request},
    });
    _pending++;
    final reply = _replies
        .then((_) async {
          if (await channel.next().timeout(timeout) != 'Ok') {
            throw StateError('Terminal input rejected');
          }
        })
        .whenComplete(() => _pending--);
    _replies = reply.catchError((Object error) {
      close();
    });
    return reply;
  }

  Future<void> text(String pane, String text) => write({
    'Send': {'pane': pane, 'data': Uint8List.fromList(utf8.encode(text))},
  });
  Future<void> key(
    String pane,
    int key,
    int mods, [
    String text = '',
    bool release = false,
  ]) => write({
    'Key': {
      'pane': pane,
      'key': key,
      'mods': mods,
      'text': text,
      'release': release,
    },
  });
  Future<void> paste(String pane, String text) => write({
    'Paste': {'pane': pane, 'text': text},
  });
  void release(JamChannel channel) {
    _channels.remove(channel);
    channel.close();
  }

  void close() {
    _closed = true;
    client.close();
    for (final channel in _channels) {
      channel.close();
    }
    _channels.clear();
  }
}
