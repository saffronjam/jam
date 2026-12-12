import 'dart:async';
import 'dart:io';

import 'package:dartssh2/dartssh2.dart';

class ConnectionCancelled implements Exception {
  const ConnectionCancelled();
}

enum ConnectionIssue implements Exception {
  unreachable('Machine unreachable'),
  timeout('Connection timed out'),
  signIn('Sign-in failed'),
  interrupted('Sign-in interrupted'),
  key('Private key unavailable'),
  passphrase('Key could not be unlocked'),
  handshake('Couldn’t establish a secure connection'),
  jamUnavailable('Jam is unavailable'),
  incompatible('Jam versions differ'),
  disconnected('Connection lost'),
  unknown('Couldn’t connect');

  const ConnectionIssue(this.title);
  final String title;

  static ConnectionIssue from(Object cause, {bool wasConnected = false}) {
    return switch (cause) {
      ConnectionIssue issue => issue,
      SSHKeyDecryptError() => passphrase,
      SSHKeyDecodeError() => key,
      SSHAuthFailError() => signIn,
      SSHAuthAbortError(:final reason?) => from(reason),
      SSHAuthAbortError() => interrupted,
      SSHHandshakeError() || SSHHostkeyError() => handshake,
      SSHChannelOpenError() || SSHChannelRequestError() => jamUnavailable,
      TimeoutException() => timeout,
      SSHSocketError(:final error) => from(error, wasConnected: wasConnected),
      SocketException() ||
      SSHDisconnectError() => wasConnected ? disconnected : unreachable,
      _ => wasConnected ? disconnected : unknown,
    };
  }
}
