import 'dart:async';
import 'dart:typed_data';

import 'package:dartssh2/dartssh2.dart';
import 'package:msgpack_dart/msgpack_dart.dart' as msgpack;

const jamVersion = 'jam/8:ghostty/483ea3d:text';
const maxFrame = 64 * 1024 * 1024;

Uint8List encodeFrame(Object value) {
  final body = msgpack.serialize(value);
  if (body.length > maxFrame) {
    throw const FormatException('Jam frame too large');
  }
  final packet = Uint8List(body.length + 4);
  ByteData.sublistView(packet).setUint32(0, body.length);
  packet.setRange(4, packet.length, body);
  return packet;
}

/// A channel may split a length prefix or deliver several messages at once.
Stream<Object> decodeFrames(Stream<Uint8List> stream) async* {
  final header = Uint8List(4);
  Uint8List? payload;
  var filled = 0;
  await for (final chunk in stream) {
    var offset = 0;
    while (offset < chunk.length) {
      final buffer = payload ?? header;
      final count = (buffer.length - filled).clamp(0, chunk.length - offset);
      buffer.setRange(filled, filled + count, chunk, offset);
      filled += count;
      offset += count;
      if (filled != buffer.length) continue;
      filled = 0;
      if (payload == null) {
        final length = ByteData.sublistView(header).getUint32(0);
        if (length == 0 || length > maxFrame) {
          throw const FormatException('Invalid Jam frame length');
        }
        payload = Uint8List(length);
      } else {
        final value = msgpack.deserialize(payload);
        payload = null;
        if (value is! String && value is! Map) {
          throw const FormatException('Invalid Jam message');
        }
        yield value as Object;
      }
    }
  }
  if (filled != 0 || payload != null) {
    throw const FormatException('Jam connection ended mid-frame');
  }
}

class JamChannel {
  JamChannel(this.socket)
    : messages = StreamIterator(decodeFrames(socket.stream));
  final SSHSocket socket;
  final StreamIterator<Object> messages;
  bool _closed = false;
  Future<Object> next() async {
    if (!await messages.moveNext()) throw StateError('Jam connection closed');
    final message = messages.current;
    if (message is Map && message.containsKey('Error')) {
      throw StateError(message['Error'].toString());
    }
    return message;
  }

  void send(Object request) => socket.sink.add(encodeFrame(request));

  void close() {
    if (_closed) return;
    _closed = true;
    socket.destroy();
    unawaited(messages.cancel());
  }
}
