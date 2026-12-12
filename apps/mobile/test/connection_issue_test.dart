import 'dart:async';
import 'dart:io';

import 'package:dartssh2/dartssh2.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:jam_mobile/connection/connection_issue.dart';

void main() {
  test('connection failures have stage-specific recovery', () {
    const network = SocketException('private socket detail');
    expect(ConnectionIssue.from(network), ConnectionIssue.unreachable);
    expect(
      ConnectionIssue.from(network, wasConnected: true),
      ConnectionIssue.disconnected,
    );
    expect(
      ConnectionIssue.from(SSHAuthAbortError('socket closed')),
      ConnectionIssue.interrupted,
    );
    expect(
      ConnectionIssue.from(SSHAuthFailError('denied')),
      ConnectionIssue.signIn,
    );
    expect(
      ConnectionIssue.from(SSHKeyDecryptError('decrypt')),
      ConnectionIssue.passphrase,
    );
    expect(
      ConnectionIssue.from(SSHChannelOpenError(2, 'missing socket')),
      ConnectionIssue.jamUnavailable,
    );
    expect(
      ConnectionIssue.from(TimeoutException('timed out')),
      ConnectionIssue.timeout,
    );
  });
}
