import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

class GridPainter extends CustomPainter {
  GridPainter(this.frame, this.offset, this.fontSize, this.cell, this.scheme);
  final Map frame;
  final Offset offset;
  final double fontSize;
  final Size cell;
  final ColorScheme scheme;

  static Size metrics(double fontSize) {
    final text = TextPainter(
      text: TextSpan(
        text: 'M',
        style: TextStyle(fontFamily: 'JetBrains Mono', fontSize: fontSize),
      ),
      textDirection: TextDirection.ltr,
    )..layout();
    final size = Size(text.width, (text.height + 1).ceilToDouble());
    text.dispose();
    return size;
  }

  Color _ink(Map c, String field) {
    final rgb = c[field] as List;
    return switch (c['${field}_source']) {
      'Background' => scheme.surface,
      'Foreground' => scheme.onSurface,
      _ => Color.fromARGB(255, rgb[0], rgb[1], rgb[2]),
    };
  }

  @override
  void paint(Canvas canvas, Size size) {
    canvas.save();
    canvas.clipRect(Offset.zero & size);
    canvas.translate(-offset.dx, -offset.dy);
    final cols = frame['cols'] as int, rows = frame['rows'] as int;
    final cells = frame['cells'] as List, cursor = frame['cursor'] as List;
    final startX = math.max(0, (offset.dx / cell.width).floor() - 1);
    final endX = math.min(cols, ((offset.dx + size.width) / cell.width).ceil());
    final startY = math.max(0, (offset.dy / cell.height).floor());
    final endY = math.min(
      rows,
      ((offset.dy + size.height) / cell.height).ceil(),
    );
    final cache = <(String, Color, bool, bool, bool, bool), TextPainter>{};
    final brush = Paint();
    for (var y = startY; y < endY; y++) {
      for (var x = startX; x < endX; x++) {
        final c = cells[y * cols + x] as Map;
        if (c['wide'] == 2) continue;
        final rect = Rect.fromLTWH(
          x * cell.width,
          y * cell.height,
          cell.width * (c['wide'] == 1 ? 2 : 1),
          cell.height,
        );
        final bg = _ink(c, 'bg');
        if (bg != scheme.surface) canvas.drawRect(rect, brush..color = bg);
        var fg = _ink(c, 'fg');
        if (c['faint'] == true && c['fg_source'] != 'Explicit') {
          fg = Color.lerp(bg, fg, 0.5)!;
        }
        if (frame['cursor_visible'] && x == cursor[0] && y == cursor[1]) {
          final cursorType = frame['cursor_style'];
          if (cursorType == 1) {
            canvas.drawRect(rect, brush..color = fg);
            fg = bg;
          } else if (cursorType == 3) {
            canvas.drawRect(
              rect.deflate(.5),
              Paint()
                ..color = fg
                ..style = PaintingStyle.stroke,
            );
          } else {
            canvas.drawRect(
              cursorType == 2
                  ? Rect.fromLTWH(rect.left, rect.bottom - 2, rect.width, 2)
                  : Rect.fromLTWH(rect.left, rect.top, 2, rect.height),
              brush..color = fg,
            );
          }
        }
        final text = c['text'] as String;
        if (text.isEmpty || text == ' ' && !c['underline'] && !c['strike']) {
          continue;
        }
        final key = (
          text,
          fg,
          c['bold'] as bool,
          c['italic'] as bool,
          c['underline'] as bool,
          c['strike'] as bool,
        );
        final p = cache.putIfAbsent(
          key,
          () => TextPainter(
            text: TextSpan(
              text: text,
              style: TextStyle(
                fontFamily: 'JetBrains Mono',
                fontSize: fontSize,
                color: fg,
                fontWeight: key.$3 ? FontWeight.bold : FontWeight.normal,
                fontStyle: key.$4 ? FontStyle.italic : FontStyle.normal,
                decoration: TextDecoration.combine([
                  if (key.$5) TextDecoration.underline,
                  if (key.$6) TextDecoration.lineThrough,
                ]),
              ),
            ),
            textDirection: TextDirection.ltr,
            maxLines: 1,
          )..layout(),
        );
        p.paint(
          canvas,
          Offset(rect.left, rect.top + (rect.height - p.height) / 2),
        );
      }
    }
    for (final p in cache.values) {
      p.dispose();
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(GridPainter old) =>
      frame != old.frame ||
      offset != old.offset ||
      fontSize != old.fontSize ||
      scheme != old.scheme;
}

String frameText(Map frame) {
  final lines = StringBuffer(),
      cells = frame['cells'] as List,
      cols = frame['cols'] as int;
  for (var y = 0; y < frame['rows']; y++) {
    final row = StringBuffer();
    for (var x = 0; x < cols; x++) {
      final c = cells[y * cols + x];
      if (c['wide'] >= 2) continue;
      row.write(c['text'] == '' ? ' ' : c['text']);
    }
    lines.write(row.toString().trimRight());
    if (frame['wrapped_rows'][y] != true && y + 1 < frame['rows']) {
      lines.writeln();
    }
  }
  return lines.toString().trimRight();
}
