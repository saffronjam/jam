import 'dart:async';

import 'package:flutter/foundation.dart';

import '../connection/connection_issue.dart';
import '../connection/session.dart';
import '../connection/target.dart';
import '../log.dart';
import 'inventory.dart';

typedef OpenMachine = Future<JamSession> Function(
  Target,
  TargetStore,
  VerifyKey,
  AskSecret,
  void Function(VoidCallback),
);

/// One authenticated transport and navigation selection per saved machine.
class MachineContext extends ChangeNotifier {
  MachineContext(
    this.target,
    this.store, {
    required this.verify,
    required this.prompt,
    required this.ended,
    this.open = JamSession.connect,
  });
  Target target;
  final TargetStore store;
  final OpenMachine open;
  final VerifyKey verify;
  final AskSecret prompt;
  final VoidCallback ended;

  final collapsed = <String>{};
  final diffStats = <String, DiffStats>{};
  bool sidebarVisible = true;
  int? _gitGeneration;
  String? workspaceId, tabId, paneId;
  bool coordinator = false;
  JamSession? session;
  Inventory? inventory;
  ConnectionIssue? error;
  bool connecting = false;
  bool _visible = false, _background = false, _refreshing = false;
  int _generation = 0, _retries = 0;
  Timer? _timer;
  VoidCallback? _cancelHandshake;
  final _credentials = <String, String>{};

  void setVisible(bool visible) {
    if (_visible == visible) {
      if (visible && session == null) connect();
      return;
    }
    _visible = visible;
    _timer?.cancel();
    if (visible) {
      if (session != null) {
        _refresh(_generation);
      } else {
        connect();
      }
    } else if (connecting && session == null) {
      _closeTransport();
      notifyListeners();
    }
  }

  void setBackground(bool value) {
    if (_background == value) return;
    _background = value;
    _timer?.cancel();
    if (value || !_visible) return;
    if (session == null) {
      connect();
    } else {
      _refresh(_generation);
    }
  }

  Future<void> connect() async {
    if (!_visible || _background || connecting || session != null) return;
    _timer?.cancel();
    final generation = ++_generation;
    bool valid() => generation == _generation && _visible;
    final cached = Map.of(_credentials);
    final provided = <String, String>{};
    connecting = true;
    error = null;
    notifyListeners();
    try {
      final result = await open(
        target,
        store,
        (type, fingerprint, previous) async {
          if (!valid()) return false;
          // Only reuse a credential with the same trusted host identity.
          cached.clear();
          _credentials.clear();
          return await verify(type, fingerprint, previous) && valid();
        },
        (label, obscure, reusable) async {
          if (!valid()) return null;
          final value = reusable ? cached.remove(label) : null;
          final answer = value ?? await prompt(label, obscure, reusable);
          if (!valid()) return null;
          if (reusable && answer != null) provided[label] = answer;
          return answer;
        },
        (close) {
          if (valid()) {
            _cancelHandshake = close;
          } else {
            close();
          }
        },
      );
      if (!valid()) {
        result.close();
        return;
      }
      _cancelHandshake = null;
      session = result;
      _credentials
        ..clear()
        ..addAll(provided);
      result.done.then<void>(
        (_) => _lost(generation, ConnectionIssue.disconnected),
        onError: (Object e) => _lost(generation, e),
      );
      await _refresh(generation);
    } on ConnectionCancelled {
      if (valid()) {
        _closeTransport();
        notifyListeners();
        ended();
      }
    } catch (e) {
      if (valid()) {
        final issue = ConnectionIssue.from(e);
        if (issue == ConnectionIssue.signIn ||
            issue == ConnectionIssue.passphrase) {
          _credentials.clear();
        }
        _closeTransport();
        error = issue;
        // Only report the classified failure. SSH errors can contain private details.
        logWarning(issue.title);
        notifyListeners();
        ended();
      }
    }
  }

  Future<void> _refresh(int generation) async {
    final connection = session;
    if (connection == null || _refreshing || !_visible || _background) return;
    _refreshing = true;
    try {
      final next = Inventory(await connection.state());
      if (generation != _generation) return;
      inventory = next;
      if (sidebarVisible && _gitGeneration != generation) {
        unawaited(_refreshDiffs(connection, next, generation));
      }
      _refreshing = false;
      connecting = false;
      _retries = 0;
      notifyListeners();
      if (_visible && !_background) {
        _timer = Timer(const Duration(seconds: 2), () => _refresh(generation));
      }
    } catch (e) {
      _lost(generation, e);
    }
  }

  Future<void> _refreshDiffs(
    JamSession connection,
    Inventory snapshot,
    int generation,
  ) async {
    _gitGeneration = generation;
    final byPath = {
      for (final w in snapshot.workspaces)
        if (w.gitPath != null) w.gitPath!: w.id,
    };
    final next = <String, DiffStats>{};
    try {
      for (final entry in byPath.entries) {
        if (generation != _generation ||
            !_visible ||
            _background ||
            !sidebarVisible) {
          return;
        }
        try {
          final summary = await connection.request<Map>({
            'GitSummary': {'workspace': entry.value},
          }, 'GitSummary');
          next[entry.key] = (
            added: summary['added'] as int,
            removed: summary['removed'] as int,
          );
        } catch (_) {
          // A workspace can leave a repository between inventory and summary reads.
        }
      }
      if (generation == _generation && !mapEquals(diffStats, next)) {
        diffStats
          ..clear()
          ..addAll(next);
        notifyListeners();
      }
    } finally {
      if (_gitGeneration == generation) _gitGeneration = null;
    }
  }

  void _lost(int generation, Object cause) {
    if (generation != _generation) return;
    _closeTransport();
    error = ConnectionIssue.from(cause, wasConnected: true);
    notifyListeners();
    if (_visible && !_background) {
      if (_retries++ < 2) {
        _timer = Timer(const Duration(seconds: 1), connect);
      } else {
        logWarning(error!.title);
        ended();
      }
    }
  }

  void _closeTransport() {
    _generation++;
    _timer?.cancel();
    _cancelHandshake?.call();
    _cancelHandshake = null;
    session?.close();
    session = null;
    connecting = false;
    _refreshing = false;
  }

  @override
  void dispose() {
    _visible = false;
    _closeTransport();
    _credentials.clear();
    super.dispose();
  }
}
