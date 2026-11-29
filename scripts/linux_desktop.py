"""Freedesktop entry for a Jam installation with a stable executable path."""

def desktop_entry(executable):
    escaped = str(executable)
    if any(ord(c) < 32 for c in escaped):
        raise ValueError("Desktop launch paths cannot contain control characters")
    for c in ('\\', '"', chr(96), '$'):
        escaped = escaped.replace(c, '\\' + c)
    escaped = escaped.replace('\\', '\\\\').replace('%', '%%')
    return ("[Desktop Entry]\nType=Application\nName=Jam\n"
            f'Exec="{escaped}"\nIcon=dev.saffronjam.Jam\n'
            "Terminal=false\nCategories=System;TerminalEmulator;\n")
