import 'dart:convert';
import 'dart:io';
import 'dart:math';

import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import 'package:shared_preferences/shared_preferences.dart';

/// A machine can use a hostname, IPv4, or IPv6. Brackets distinguish an
/// IPv6 address with a port from a bare IPv6 address.
typedef SshDestination = ({String host, String user, int port});

SshDestination parseDestination(String input) {
  final text = input.trim();
  if (text.isEmpty || RegExp(r'[\s/\\]').hasMatch(text)) {
    throw const FormatException(
      'Enter an SSH destination, e.g. dev@dev-server.',
    );
  }
  final parts = text.split('@');
  if (parts.length > 2 || parts.first.isEmpty || parts.last.isEmpty) {
    throw const FormatException('Use username@host or a hostname.');
  }
  final user = parts.length == 2 ? parts.first : '';
  final address = parts.last;
  String host = address;
  String? portText;
  if (address.startsWith('[')) {
    final match = RegExp(r'^\[([^\]]+)\](?::(.*))?$').firstMatch(address);
    if (match == null ||
        InternetAddress.tryParse(match[1]!)?.type != InternetAddressType.IPv6) {
      throw const FormatException('Enter an IPv6 address inside the brackets.');
    }
    host = match[1]!;
    portText = match[2];
  } else if (':'.allMatches(address).length > 1) {
    if (InternetAddress.tryParse(address)?.type != InternetAddressType.IPv6) {
      throw const FormatException('Use [IPv6]:port to specify a port.');
    }
  } else {
    final colon = address.indexOf(':');
    if (colon >= 0) {
      host = address.substring(0, colon);
      portText = address.substring(colon + 1);
    }
    if (host.isEmpty || host.contains(RegExp(r'[\[\]]'))) {
      throw const FormatException('Enter a hostname or IP address.');
    }
  }
  final port = portText == null ? 22 : int.tryParse(portText, radix: 10);
  if (port == null || port < 1 || port > 65535) {
    throw const FormatException('Use a port between 1 and 65535.');
  }
  return (host: host, user: user, port: port);
}

class Target {
  const Target(this.id, this.name, this.host, this.port, this.user);
  final String id, name, host, user;
  final int port;
  static String newId() {
    final random = Random.secure();
    return base64Url.encode(List.generate(16, (_) => random.nextInt(256)));
  }

  Map<String, Object> toJson() => {
    'id': id,
    'name': name,
    'host': host,
    'port': port,
    'user': user,
  };
  factory Target.fromJson(Map value) => Target(
    value['id'],
    value['name'],
    value['host'],
    value['port'],
    value['user'],
  );

  String get endpoint => '$user@${host.contains(':') ? '[$host]' : host}:$port';
  String get pinKey =>
      'jam.pin.${base64Url.encode(utf8.encode(jsonEncode([host.toLowerCase(), port])))}';
}

class TargetStore {
  TargetStore(this.prefs);
  final SharedPreferences prefs;
  final secrets = const FlutterSecureStorage();
  List<Target> read() => (prefs.getStringList('targets') ?? [])
      .map((s) => Target.fromJson(jsonDecode(s)))
      .toList();

  Future<void> save(List<Target> targets) async {
    await prefs.setStringList('targets', [
      for (final t in targets) jsonEncode(t.toJson()),
    ]);
  }

  Future<String?> privateKey(Target target) =>
      secrets.read(key: 'jam.key.${target.id}');
  Future<void> setKey(Target target, String? pem) => pem == null
      ? secrets.delete(key: 'jam.key.${target.id}')
      : secrets.write(key: 'jam.key.${target.id}', value: pem);
}
