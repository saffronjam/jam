import 'dart:ffi';

import 'package:ffi/ffi.dart';
import 'package:flutter/foundation.dart';

const _asset = 'package:jam_mobile/terminal/mirror.dart';

@Native<Pointer<Utf8> Function(Pointer<Utf8>)>(
  assetId: _asset,
  symbol: 'jam_mobile_log_warning',
)
external Pointer<Utf8> _warning(Pointer<Utf8> message);

@Native<Void Function(Pointer<Utf8>)>(
  assetId: _asset,
  symbol: 'jam_mobile_free_string',
)
external void _freeString(Pointer<Utf8> text);

void logWarning(String message) {
  using((arena) {
    final line = _warning(message.toNativeUtf8(allocator: arena));
    try {
      debugPrint(line.toDartString());
    } finally {
      _freeString(line);
    }
  });
}
