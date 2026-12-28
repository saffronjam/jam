import 'dart:convert';
import 'dart:ffi';
import 'dart:typed_data';

import 'package:ffi/ffi.dart';

@Native<Pointer<Void> Function(Pointer<Uint8>, Size)>(
  symbol: 'jam_mobile_snapshot',
)
external Pointer<Void> _snapshot(Pointer<Uint8> data, int length);
@Native<Void Function(Pointer<Void>, Pointer<Uint8>, Size)>(
  symbol: 'jam_mobile_output',
)
external void _output(Pointer<Void> term, Pointer<Uint8> data, int length);
@Native<Bool Function(Pointer<Void>, Uint16, Uint16)>(
  symbol: 'jam_mobile_geometry',
)
external bool _geometry(Pointer<Void> term, int cols, int rows);
@Native<Void Function(Pointer<Void>, Int32)>(symbol: 'jam_mobile_scroll')
external void _scroll(Pointer<Void> term, int lines);
@Native<Pointer<Utf8> Function(Pointer<Void>)>(symbol: 'jam_mobile_frame')
external Pointer<Utf8> _frame(Pointer<Void> term);
@Native<Void Function(Pointer<Utf8>)>(symbol: 'jam_mobile_free_string')
external void _freeString(Pointer<Utf8> text);
@Native<Void Function(Pointer<Void>)>(symbol: 'jam_mobile_free')
external void _free(Pointer<Void> term);

class TerminalMirror {
  Pointer<Void> _handle = nullptr;
  bool get ready => _handle != nullptr;
  void snapshot(Uint8List bytes) {
    using((arena) {
      final ptr = arena<Uint8>(bytes.length);
      ptr.asTypedList(bytes.length).setAll(0, bytes);
      final next = _snapshot(ptr, bytes.length);
      if (next == nullptr) {
        throw const FormatException('Unsupported terminal snapshot');
      }
      dispose();
      _handle = next;
    });
  }

  void output(Uint8List bytes) {
    if (!ready) throw const FormatException('Missing terminal snapshot');
    using((arena) {
      final ptr = arena<Uint8>(bytes.length);
      ptr.asTypedList(bytes.length).setAll(0, bytes);
      _output(_handle, ptr, bytes.length);
    });
  }

  void geometry(int cols, int rows) {
    if (!ready || !_geometry(_handle, cols, rows)) {
      throw const FormatException('Invalid terminal size');
    }
  }

  void scroll(int lines) {
    if (ready) _scroll(_handle, lines);
  }

  Map<String, dynamic>? frame() {
    final raw = _frame(_handle);
    if (raw == nullptr) throw StateError('Unable to render terminal');
    try {
      final text = raw.toDartString();
      if (text.isEmpty) return null;
      final value = jsonDecode(text) as Map<String, dynamic>;
      final runs = value.remove('runs') as List;
      value['cells'] = [
        for (final run in runs) ...List.filled(run[0] as int, run[1]),
      ];
      return value;
    } finally {
      _freeString(raw);
    }
  }

  void dispose() {
    if (ready) _free(_handle);
    _handle = nullptr;
  }
}
